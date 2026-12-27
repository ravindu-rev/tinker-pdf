//! Ruling 4: the same document renders to the same bytes, on every target.
//!
//! This is the test that turns "achievable" into "demonstrated". Nothing on a
//! pixel path calls the platform's `libm` any more, and `cargo xtask libm`
//! fails the build if something starts to — but that guards the *mechanism*.
//! The property itself is only proved by rendering on Linux, Windows, macOS
//! and wasm and getting identical bytes, which is what CI runs this file for.
//!
//! # Why hashes rather than committed images
//!
//! A golden PNM for each of these would be a few hundred kilobytes of binary
//! in the repository that no reviewer can read, and a diff nobody can assess.
//! A hash is thirty-two bytes and fails just as loudly. What it cannot do is
//! tell you *how* the output changed — so when one of these fails, render the
//! page and compare it with `pdfcmp` against a build that passes. The failure
//! message says so, because that is the question the person reading it will
//! have.
//!
//! # When one of these fails
//!
//! It means one of two things, and they need opposite responses:
//!
//! - **The same target now renders differently.** A deliberate change to
//!   rendering — then update the hash in the same commit that caused it, and
//!   say in the message what moved.
//! - **Two targets disagree.** A determinism bug. Do not update the hash;
//!   find the arithmetic that is not target-stable. That is the failure this
//!   file exists for, and it is the one that is silent everywhere else.
//!
//! # The three document hashes moved once, and this is why
//!
//! *August 2026.* Every file this engine writes now carries the trailer `/ID`
//! of 7.5.5 Table 15, which it never did on any path — an outside reader found
//! that, and the strict validator refuses it now. So the synthesised document,
//! the synthesised fixed document and the synthesised book are all seventy-odd
//! bytes longer than they were and hash differently. Nothing about the
//! *rendering* moved: the render fingerprints beside them did not change, which
//! is the pair of facts that says this was the writer rather than the
//! rasterizer. The identifier is a hash of the document rather than of the
//! moment, so these hashes stay stable across targets and runs, which is the
//! property ruling 4 needs and a timestamped identifier could not have given.
//!
//! # Why every fixture asserts that it painted something
//!
//! *Added August 2026.* The `text` fixture named Helvetica and embedded no
//! program. The engine bundles no faces by design, so every glyph resolved to
//! nothing, the page came out uniformly white, and its committed fingerprint
//! was the hash of a blank 200x100 page — bit for bit the same as a document
//! that draws nothing at all. It had been that from the day it was written,
//! and it passed the whole time, on all four targets, because a blank page is
//! extremely stable.
//!
//! That is the failure mode a hash cannot show you: a fixture measuring
//! nothing is indistinguishable from a fixture measuring something, right up
//! until you ask what it covers. So each fixture now carries the least ink it
//! may paint and is checked against it before it is hashed. A page that
//! stops drawing fails here rather than quietly becoming the new baseline.

#![cfg_attr(
    not(feature = "full"),
    allow(
        dead_code,
        unused_imports,
        unused_variables,
        reason = "a build that leaves some of the parts out runs the tests of the others"
    )
)]

mod annotation_support;
mod flat_form_support;
mod mathml_support;
mod written_support;

use std::sync::Arc;

use tinker_pdf::{
    Bitmap, CacheLimits, CommandStream, Document, DocumentBuilder, Hinting, OpenOptions,
    PixelRegion, RenderOptions, RenderWarning, SimpleFontProvider, SvgOptions, SvgWarning,
};
use tinker_pdf_color::icc::{Intent, Link, Output, Profile, Transform};

mod icc_support;
use icc_support::transforms;

mod type1_support;

mod type42_support;

mod matching_support;

mod outline_support;

mod postscript_support;

mod autohint_support;

mod colour_support;
mod epub_support;

mod text_support;

mod render_support;
use render_support::{
    axial_page, bilevel_page, blend_grid_page, curvy_font, image_page as analytic_image_page, ink,
    intents_page, jpeg_minified_page, jpx_minified_page, pen_page, radial_page, symbol_face,
    symbols_page,
};
/// The pages the render group times as well, written byte by byte: the
/// overprint page is one picture here and one operation there.
#[allow(dead_code, reason = "the bench reads inputs this file does not")]
#[path = "../benches/support/plates.rs"]
mod plates;

/// The file whose objects lie in object streams, that the writer's own tests save.
#[path = "../../tinker-pdf-cos/tests/packed_support/mod.rs"]
mod packed_support;

/// The file of values that are easily spelled as others, that the normalised form's own
/// tests save.
mod odd_support;

/// The report made in code that the layout group times, and its markup.
#[path = "../benches/support/made.rs"]
#[cfg(feature = "html")]
mod made;
use plates::overprint_page;
// The predefined CMaps the substituted CJK page reads its collection through
// are the `cmap-predefined` feature's; a build without them reports and never
// guesses (FT-01.3), so that fixture, its face and the way it opens are that
// build's.
#[cfg(feature = "cmap-predefined")]
use render_support::{fallback_face, substituted_cjk_page};

/// The options the `overprint` page is hashed with: the defaults, with
/// overprint simulated (`docs/design/overprint-separations.md`).
fn simulating_overprint() -> RenderOptions {
    RenderOptions {
        simulate_overprint: true,
        ..RenderOptions::default()
    }
}

/// The options the `darkened_text` page is hashed with: the defaults, with
/// stems darkened (`docs/design/hinting.md`, "Stem darkening").
fn darkening_stems() -> RenderOptions {
    RenderOptions {
        stem_darkening: true,
        ..RenderOptions::default()
    }
}

/// The options the `hinted_text` page is hashed with: the defaults, with the
/// face's own TrueType programs fitting each glyph to the pixel grid and no
/// antialiasing, so every pixel is whole or empty (`docs/design/hinting.md`,
/// FT-04b.14).
fn hinting_monochrome() -> RenderOptions {
    RenderOptions {
        hinting: Hinting::Font,
        antialias: false,
        ..RenderOptions::default()
    }
}

/// How a fixture's document is opened, and which of its pages is hashed.
///
/// *Added by milestone 13.* Every fixture above the fifteenth is a PDF, a comic
/// archive or a fixed document, and all three have one thing in common that
/// nothing in this file had to say out loud: **their page count is a property
/// of the file.** `Document::open` is the whole of what they need and page 0 is
/// the only page a caller could mean.
///
/// A reflowable book is not like that. Its page box is the *caller's* number,
/// its page count is a function of that number, and it has no face of its own
/// unless the book carries one — so opening it needs two decisions this enum
/// makes explicit rather than defaulting.
enum Open {
    /// `Document::open`, page 0. The first fourteen.
    Closed,
    /// A reflowable book at a page box, with this file's own synthetic face,
    /// hashing the page at `at`.
    Book {
        /// The page box in points, which decides the page count.
        page: (f64, f64),
        /// Which page is hashed.
        at: u32,
    },
    /// `Document::open_with`, page 0, with [`fallback_face`] — built in
    /// `render_support` byte by byte, as `curvy_font` is — as the host's
    /// provider: a page whose composite fonts embed nothing, drawn by a
    /// substituted face read by character (`docs/design/fallback-faces.md`).
    /// Built with the `cmap-predefined` feature, whose CMaps it reads through.
    #[cfg(feature = "cmap-predefined")]
    Substituted,
    /// `Document::open_with`, page 0, with [`symbol_face`] — built in
    /// `render_support`, a box of its own size for each glyph its `post`
    /// table names — as the host's provider: a page whose Symbol and
    /// ZapfDingbats fonts embed nothing, drawn by each code's glyph name
    /// (`docs/design/symbol-faces.md`).
    Symbolic,
    /// [`Open::Book`], for a book set in `hyphens: auto` whose text holds no
    /// hyphen of its own: [`opened`] holds the page at `at` to ending at
    /// least one line at an automatic point
    /// ([`assert_a_line_ends_at_an_automatic_point`]) before anything hashes
    /// it. Built with the `hyphenation` feature, whose dictionaries it needs.
    #[cfg(all(feature = "epub", feature = "hyphenation"))]
    Hyphenated {
        /// The page box in points, which decides the page count.
        page: (f64, f64),
        /// Which page is hashed.
        at: u32,
    },
    /// `Document::open_with`, page 0, with [`matched_face`] — built in
    /// `matching_support` — as the host's provider and metric matching on: a
    /// page whose font embeds nothing, drawn by a substitute fitted to its
    /// widths, scaled to its heights, emboldened to its stem and sheared to
    /// its italic angle (`docs/design/metric-substitution.md`).
    Matched,
}

/// A named page: how to build it, and the least ink it may draw.
struct Fixture {
    name: &'static str,
    build: fn() -> Vec<u8>,
    /// How it is opened. See [`Open`].
    open: Open,
    /// The options its page is rendered with wherever it is hashed: the
    /// defaults for every page but one whose path needs a switch, such as
    /// `overprint`, drawn with overprint simulated. A fixture with the
    /// defaults hashes as it always has.
    options: fn() -> RenderOptions,
    /// The fewest non-background pixels this page may paint.
    ///
    /// A floor, not a measurement — roughly half of what the page draws
    /// today, so an ordinary rendering change moves the hash and leaves this
    /// alone, while a fixture that has stopped drawing trips it. The point is
    /// that "the fingerprints did not move" cannot again be evidence about a
    /// path the fixture never exercised.
    least_ink: usize,
}

/// The face every reflowable fixture here is set in.
///
/// [`curvy_font`], the six-shape synthetic face this file already builds for
/// the `text` fixture, handed to the engine as a host would hand it a system
/// font. **A book that embeds no face has no closed answer without one**: the
/// engine bundles no faces by design, so every glyph of every committed book
/// resolves to nothing and its pages come out blank — which is the exact
/// failure this file's own documentation describes, a fixture measuring
/// nothing being indistinguishable from a fixture measuring something.
///
/// A provider is *usually* an arrangement made outside the document, and
/// `text_page`'s doc comment refuses one for that reason. This one is not: the
/// face is written byte by byte forty lines from here, so it is as much a part
/// of this file as the page is, and ruling 4 still holds over every target
/// including `wasm32`, where there are no font directories to read.
fn book_face() -> Arc<SimpleFontProvider> {
    Arc::new(SimpleFontProvider::new(curvy_font()))
}

/// The provider [`Open::Substituted`] opens with: [`fallback_face`], with its
/// `cmap` and its `vert`, answering symbolic requests too, as a CJK font's
/// descriptor says it is.
#[cfg(feature = "cmap-predefined")]
fn substitute_face() -> Arc<SimpleFontProvider> {
    Arc::new(SimpleFontProvider::new(fallback_face(true, true)).substituting_symbolic())
}

/// The provider [`Open::Matched`] opens with: [`matched_face`].
fn matched_face() -> Arc<SimpleFontProvider> {
    Arc::new(SimpleFontProvider::new(matching_support::truetype(
        &matching_support::matched_face(),
    )))
}

/// The provider [`Open::Symbolic`] opens with: [`symbol_face`], naming its
/// glyphs, answering symbolic requests too.
fn symbolic_face() -> Arc<SimpleFontProvider> {
    Arc::new(SimpleFontProvider::new(symbol_face(true, &[])).substituting_symbolic())
}

/// A fixture's document, opened as [`Open`] says, and the page it hashes.
fn opened(fixture: &Fixture) -> (Document, u32) {
    match fixture.open {
        Open::Closed => (
            converted(
                "opened",
                Document::open((fixture.build)()).expect("it opens"),
            ),
            0,
        ),
        Open::Book { page, at } => (
            converted(
                "opened",
                Document::open_with(
                    (fixture.build)(),
                    &OpenOptions::at_page(page.0, page.1).with_fonts(book_face()),
                )
                .expect("it opens"),
            ),
            at,
        ),
        #[cfg(feature = "cmap-predefined")]
        Open::Substituted => (
            converted(
                "opened",
                Document::open_with(
                    (fixture.build)(),
                    &OpenOptions::default().with_fonts(substitute_face()),
                )
                .expect("it opens"),
            ),
            0,
        ),
        Open::Symbolic => (
            converted(
                "opened",
                Document::open_with(
                    (fixture.build)(),
                    &OpenOptions::default().with_fonts(symbolic_face()),
                )
                .expect("it opens"),
            ),
            0,
        ),
        Open::Matched => (
            converted(
                "opened",
                Document::open_with(
                    (fixture.build)(),
                    &OpenOptions::default()
                        .with_fonts(matched_face())
                        .with_metric_matching(true),
                )
                .expect("it opens"),
            ),
            0,
        ),
        #[cfg(all(feature = "epub", feature = "hyphenation"))]
        Open::Hyphenated { page, at } => {
            let document = converted(
                "opened",
                Document::open_with(
                    (fixture.build)(),
                    &OpenOptions::at_page(page.0, page.1).with_fonts(book_face()),
                )
                .expect("it opens"),
            );
            assert_a_line_ends_at_an_automatic_point(fixture, &document, at);
            (document, at)
        }
    }
}

/// The rendered bytes of one page, hashed.
fn fingerprint(fixture: &Fixture) -> String {
    fingerprint_with(fixture, &(fixture.options)())
}

/// The rendered bytes of one page drawn with `options`, hashed.
fn fingerprint_with(fixture: &Fixture, options: &RenderOptions) -> String {
    let (document, at) = opened(fixture);
    let bitmap = document.page(at).expect("a page").render(options);
    hashed(fixture, &bitmap)
}

/// A fixture's page as one bitmap, checked for ink and faces ([`checked`])
/// and hashed with its dimensions.
fn hashed(fixture: &Fixture, bitmap: &Bitmap) -> String {
    checked(fixture, bitmap);

    // The dimensions go into the hash as well: two renders that differ only
    // in size would otherwise have to differ in content to be caught, and a
    // rounding change at the page-size boundary is exactly the kind of thing
    // that does not.
    let mut input = Vec::with_capacity(bitmap.data.len() + 8);
    input.extend_from_slice(&bitmap.width.to_be_bytes());
    input.extend_from_slice(&bitmap.height.to_be_bytes());
    input.extend_from_slice(&bitmap.data);

    tinker_pdf_crypto::sha2::sha256(&input)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Asserts a fixture's page painted at least its floor of ink and named no
/// font this build cannot draw.
fn checked(fixture: &Fixture, bitmap: &Bitmap) {
    let drawn = ink(bitmap);
    assert!(
        drawn >= fixture.least_ink,
        "the {} fixture painted {drawn} pixels, fewer than the {} it is \
         supposed to: it is measuring less than it claims, and its \
         fingerprint is not evidence about anything until that is fixed. \
         Warnings: {:?}",
        fixture.name,
        fixture.least_ink,
        bitmap.warnings,
    );
    assert!(
        !bitmap.warnings.contains(&RenderWarning::UnreadableFont),
        "the {} fixture named a font this build cannot draw, so its glyphs \
         are missing from the fingerprint",
        fixture.name,
    );
}

/// Text, which exercises glyph rasterisation — the densest source of
/// coverage arithmetic in the engine.
///
/// The face is embedded rather than named. A document naming one of the
/// standard 14 carries no outlines, and the engine bundles none, so every
/// glyph in the version of this fixture that stood here until August 2026
/// resolved to nothing and the page was blank. A host `FontProvider` would
/// also have put ink on it, but the provider is the *host's* configuration —
/// a fixture that depends on one is measuring an arrangement made outside the
/// document, and ruling 4 is a claim about documents. Embedding keeps this
/// page closed: everything it renders from is in the file.
fn text_page() -> Vec<u8> {
    let mut builder = DocumentBuilder::new();
    // The whole face, so that the only thing between these bytes and the
    // pixels is the renderer. Subsetting is correct and tested elsewhere; if
    // it ran here, a change to the subsetter would move a fingerprint whose
    // failure message talks about rendering.
    builder.set_subset_fonts(false);
    assert!(
        builder.add_embedded_font(b"F0", b"Curvy", &curvy_font()),
        "the synthetic face parses as a TrueType program"
    );
    // Both lines are sized to end inside the page: ink that falls off the
    // canvas is clipped away and contributes nothing to the fingerprint, so
    // an overlong line is coverage that looks like it is being measured and
    // is not. The second starts on a half-pixel so the same shapes land on a
    // different sub-pixel phase.
    builder.add_page(200.0, 100.0, |page| {
        page.text(b"F0", 14.0, 10.0, 60.0, "Determinism, and the");
        page.text(b"F0", 9.0, 10.5, 40.0, "quick brown fox jumps 0123456789");
    });
    built("text page", builder)
}

/// Liberation Sans Regular, a committed face whose `fpgm`, `prep`, `cvt ` and
/// glyph programs hint it, included by bytes so the `wasm32-wasip1` leg reads
/// no file.
fn hinted_face() -> Vec<u8> {
    include_bytes!("../../tinker-pdf-font/data/liberation/LiberationSans-Regular.ttf").to_vec()
}

/// The `hinted_text` page: three lines of [`hinted_face`], embedded whole as
/// [`text_page`] embeds its face, at 16, 11 and 8 points, so at 72 dpi the
/// hinter runs each glyph's program at three sizes small text is read at. The
/// last line starts on a half-pixel, which a hinted glyph's origin rounds
/// away.
fn hinted_text_page() -> Vec<u8> {
    let mut builder = DocumentBuilder::new();
    builder.set_subset_fonts(false);
    assert!(
        builder.add_embedded_font(b"F0", b"LiberationSans", &hinted_face()),
        "Liberation Sans parses as a TrueType program"
    );
    builder.add_page(200.0, 100.0, |page| {
        page.text(b"F0", 16.0, 8.0, 70.0, "Hinted, at sixteen");
        page.text(b"F0", 11.0, 8.0, 45.0, "quick brown fox 0123");
        page.text(b"F0", 8.0, 8.5, 25.0, "jumps over the lazy dog 456789");
    });
    built("hinted text page", builder)
}

/// The committed variable faces (`crates/tinker-pdf-font/tests/variable/`),
/// included by bytes so the `wasm32-wasip1` leg reads no file: a `glyf` face
/// over `wght`, `wdth`, `slnt` and `opsz`, and a CFF2 face over `wght` and
/// `wdth`, each covering the space, the full stop, the colon and `H`, `I`
/// and `O`.
const VARIABLE_GLYF: &[u8] =
    include_bytes!("../../tinker-pdf-font/tests/variable/variable-glyf.ttf");
const VARIABLE_CFF2: &[u8] =
    include_bytes!("../../tinker-pdf-font/tests/variable/variable-cff2.otf");

/// What the variable pages show: the faces' letters and marks.
const VARIABLE_TEXT: [&str; 10] = ["H", "I", "O", ":", " ", "H", ".", "I", ".", "O"];

/// [`VARIABLE_TEXT`] as the CFF2 face's glyphs, each the one its character's
/// `cmap` entry names.
fn variable_cff2_glyphs() -> Vec<u16> {
    let sfnt = tinker_pdf_font::Sfnt::parse(VARIABLE_CFF2).expect("the CFF2 face");
    VARIABLE_TEXT
        .iter()
        .map(|text| {
            let c = text.chars().next().expect("a character");
            sfnt.glyph_for_char(c).expect("the face covers it")
        })
        .collect()
}

/// The `variable_instances` page (FT-05.16): the builder's static instances
/// of the committed variable faces (FT-05.12), each embedded whole as
/// [`text_page`] embeds its face — the `glyf` face at its Black named
/// instance and at coordinates no instance names, a weight between two, a
/// narrower width and half its slant, and the CFF2 face at its heavy and
/// wide named instance, a CID-keyed `CFF ` face — a line each, at 18, 14 and
/// 16 points, the second on a half point.
fn variable_instances_page() -> Vec<u8> {
    use tinker_pdf::{FontCoordinate, FontInstance, Glyph};
    let mut builder = DocumentBuilder::new();
    builder.set_subset_fonts(false);
    assert!(
        builder.add_embedded_font_at(
            b"F0",
            b"VariableGlyf-Black",
            VARIABLE_GLYF,
            &FontInstance::Named(3)
        ),
        "the glyf face's Black instance"
    );
    let between = FontInstance::User(vec![
        FontCoordinate::new(*b"wght", 640.0),
        FontCoordinate::new(*b"wdth", 87.5),
        FontCoordinate::new(*b"slnt", -6.0),
    ]);
    assert!(
        builder.add_embedded_font_at(b"F1", b"VariableGlyf-Between", VARIABLE_GLYF, &between),
        "the glyf face at coordinates no instance names"
    );
    assert!(
        builder.add_cid_font_at(
            b"F2",
            b"VariableCff2-HeavyWide",
            VARIABLE_CFF2,
            &FontInstance::Named(4)
        ),
        "the CFF2 face's heavy and wide instance"
    );
    let glyphs: Vec<Glyph<'_>> = variable_cff2_glyphs()
        .into_iter()
        .zip(VARIABLE_TEXT)
        .map(|(id, text)| Glyph { id, text })
        .collect();
    let line: String = VARIABLE_TEXT.concat();
    builder.add_page(200.0, 100.0, |page| {
        page.text(b"F0", 18.0, 10.0, 70.0, &line);
        page.text(b"F1", 14.0, 10.5, 45.0, &line);
        assert!(page.glyphs(b"F2", 16.0, 10.0, 18.0, &glyphs));
    });
    built("variable instances page", builder)
}

/// The `variable_cff2` page (FT-05.16): the committed CFF2 face itself in a
/// `/FontFile3` `/OpenType` stream, as no builder writes it, drawn at its
/// default instance (FT-05.13) — through a simple font, each code reaching
/// its glyph by the face's `cmap`, and through a composite one, each CID the
/// glyph index — a line each, at 20 and 13 points, the second on a half
/// point.
fn variable_cff2_page() -> Vec<u8> {
    let cids: String = variable_cff2_glyphs()
        .iter()
        .map(|glyph| format!("{glyph:04X}"))
        .collect();
    let line: String = VARIABLE_TEXT.concat();
    let content =
        format!("BT /F1 20 Tf 10 60 Td ({line}) Tj ET\nBT /F2 13 Tf 10.5 25 Td <{cids}> Tj ET");
    let widths: String = (32..=126).map(|_| "600 ").collect();
    let stream = |extra: &str, bytes: &[u8]| {
        let mut out = format!("<< /Length {} {extra} >>\nstream\n", bytes.len()).into_bytes();
        out.extend_from_slice(bytes);
        out.extend_from_slice(b"\nendstream");
        out
    };
    let objects: Vec<Vec<u8>> = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] \
          /Resources << /Font << /F1 5 0 R /F2 8 0 R >> >> /Contents 4 0 R >>"
            .to_vec(),
        stream("", content.as_bytes()),
        format!(
            "<< /Type /Font /Subtype /Type1 /BaseFont /VariableCff2 /FirstChar 32 \
             /LastChar 126 /Widths [{widths}] /Encoding /WinAnsiEncoding \
             /FontDescriptor 6 0 R >>"
        )
        .into_bytes(),
        b"<< /Type /FontDescriptor /FontName /VariableCff2 /Flags 32 \
          /FontBBox [-200 -300 1200 1100] /ItalicAngle 0 /Ascent 800 /Descent -200 \
          /CapHeight 700 /StemV 80 /FontFile3 7 0 R >>"
            .to_vec(),
        stream("/Subtype /OpenType", VARIABLE_CFF2),
        b"<< /Type /Font /Subtype /Type0 /BaseFont /VariableCff2 /Encoding /Identity-H \
          /DescendantFonts [9 0 R] >>"
            .to_vec(),
        b"<< /Type /Font /Subtype /CIDFontType0 /BaseFont /VariableCff2 \
          /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> \
          /FontDescriptor 6 0 R /DW 600 >>"
            .to_vec(),
    ];
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::with_capacity(objects.len());
    for (index, object) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", index + 1).as_bytes());
        out.extend_from_slice(object);
        out.extend_from_slice(b"\nendobj\n");
    }
    let xref = out.len();
    out.extend_from_slice(
        format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
    );
    for offset in offsets {
        out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    out
}

/// The `text` page with each line's font selected by a graphics state
/// rather than by `Tf` (8.4.5's `/Font [font size]`), and the page's `/Font`
/// taken away, so every reader reaches the face by the reserved name the state
/// gives it.
///
/// Made from [`text_page`]'s own bytes, each `/F0 n Tf` moved into a state
/// `/Sn` naming the face's object at size `n`: the same face, lines and
/// positions, so its fingerprint is the `text` page's — a font a state selects
/// draws as its `Tf` twin on every target.
fn gs_text_page() -> Vec<u8> {
    use tinker_pdf_cos::{
        CosDocument, Dict, DocumentEditor, Object, Resolve, StreamData, WriteMode, WriteOptions,
    };
    let doc = Arc::new(CosDocument::open(text_page()).expect("the text page opens"));
    let key = |name: &[u8]| doc.intern(name);
    let catalog = Resolve::catalog(&*doc).expect("a catalog");
    let pages = doc.resolve_key(&catalog, key(b"Pages"));
    let kids = doc.resolve_key(pages.as_dict().expect("a page tree"), key(b"Kids"));
    let page_ref = kids
        .as_array()
        .and_then(<[Object]>::first)
        .and_then(Object::as_objref)
        .expect("one page");
    let page = doc.get(page_ref).expect("the page reads");
    let mut page = page.as_dict().expect("a page dictionary").clone();
    let resources = doc.resolve_key(&page, key(b"Resources"));
    let resources = resources.as_dict().expect("resources");
    let face = doc
        .resolve_key(resources, key(b"Font"))
        .as_dict()
        .and_then(|fonts| fonts.get_ref(key(b"F0")))
        .expect("the face is an object");
    let contents = page.get_ref(key(b"Contents")).expect("one content stream");
    let content = String::from_utf8(doc.stream_decoded(contents).expect("the content decodes"))
        .expect("the content is text");
    let mut moved = content.clone();
    for size in [14, 9] {
        let tf = format!("BT /F0 {size} Tf ");
        assert_eq!(
            moved.matches(&tf).count(),
            1,
            "the page sets size {size} once"
        );
        moved = moved.replace(&tf, &format!("/S{size} gs BT "));
    }

    let mut states = Dict::new();
    for size in [14, 9] {
        let mut state = Dict::new();
        state.insert(
            key(b"Font"),
            Object::Array(vec![Object::Ref(face), Object::Int(size)]),
        );
        states.insert(key(format!("S{size}").as_bytes()), Object::Dict(state));
    }
    let mut scope = Dict::new();
    for (name, value) in resources.iter() {
        if *name != key(b"Font") {
            scope.insert(*name, value.clone());
        }
    }
    scope.insert(key(b"ExtGState"), Object::Dict(states));
    page.insert(key(b"Resources"), Object::Dict(scope));

    let mut editor = DocumentEditor::new(Arc::clone(&doc));
    editor.put(page_ref, Object::Dict(page));
    editor.put_stream(
        contents,
        StreamData {
            dict: Dict::new(),
            data: moved.into_bytes(),
        },
    );
    let out = editor.save(&WriteOptions {
        mode: WriteMode::Rewrite,
        ..WriteOptions::default()
    });
    written_support::rewritten("gs text page", doc.bytes(), &out);
    out
}

/// Curves and strokes at an angle, where flattening tolerance and the
/// stroker's joins decide individual pixels.
fn curves_page() -> Vec<u8> {
    let content = "0.2 0.4 0.9 RG 3 w 1 J 1 j\n\
                   10 10 m 40 90 80 10 110 60 c S\n\
                   0.9 0.2 0.2 rg\n\
                   20 20 m 60 75 l 100 25 l f\n\
                   0 0 0 RG 0.7 w\n\
                   15 85 m 115 15 l S";
    page_with(content, 130.0, 100.0)
}

/// A shading, which is evaluated per pixel and so multiplies any instability
/// by the area it covers.
fn shading_page() -> Vec<u8> {
    let content = "q 0 0 120 80 re W n /Sh0 sh Q";
    format!(
        "%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 120 80]\n\
   /Resources << /Shading << /Sh0 5 0 R >> >> /Contents 4 0 R >>\nendobj\n\
4 0 obj\n<< /Length {} >>\nstream\n{content}\nendstream\nendobj\n\
5 0 obj\n<< /ShadingType 2 /ColorSpace /DeviceRGB /Coords [0 0 120 80]\n\
   /Function << /FunctionType 2 /Domain [0 1] /C0 [1 0 0] /C1 [0 0 1] /N 1 >>\n\
   /Extend [true true] >>\nendobj\n\
trailer\n<< /Size 6 /Root 1 0 R >>\n%%EOF\n",
        content.len()
    )
    .into_bytes()
}

/// A shading pattern used as a fill *and* as a stroke.
///
/// *Added August 2026, with gap 07.* `fill_with_pattern` had no fingerprint
/// at all before this. The `shading` fixture above covers `sh`, which is a
/// different loop over the canvas — the pattern path has its own inverse
/// transform, its own coverage mask and, since gap 07, a stroked outline
/// feeding it. Three things here are in no other fixture:
///
/// - the pattern's `/Matrix`, whose inverse is what maps a device pixel back
///   into pattern space, at a rotation so that all four of its coefficients
///   matter;
/// - a stroked outline used as the shape a pattern fills, with a curve, so
///   the stroker's flattening lands inside the pattern's coverage arithmetic;
/// - a paint-time CTM that is *not* the identity, which is the anchoring
///   guarantee of 8.7.3.1 expressed as bytes: the fingerprint moves if the
///   pattern ever starts following it.
fn pattern_page() -> Vec<u8> {
    let content = "/Pattern cs /P0 scn\n\
                   10 10 m 40 70 70 10 110 60 c 110 10 l h f\n\
                   /Pattern CS /P0 SCN 6 w 1 J 1 j\n\
                   q 1.5 0 0 1.5 5 5 cm\n\
                   5 5 m 20 40 40 5 60 28 c S\n\
                   Q";
    format!(
        "%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 120 80]\n\
   /Resources << /Pattern << /P0 5 0 R >> >> /Contents 4 0 R >>\nendobj\n\
4 0 obj\n<< /Length {} >>\nstream\n{content}\nendstream\nendobj\n\
5 0 obj\n<< /PatternType 2 /Matrix [0.8 0.6 -0.6 0.8 15 -10]\n\
   /Shading << /ShadingType 2 /ColorSpace /DeviceRGB /Coords [0 0 100 0]\n\
     /Function << /FunctionType 2 /Domain [0 1]\n\
                  /C0 [0.9 0.1 0] /C1 [0 0.2 0.9] /N 1 >>\n\
     /Extend [true true] >> >>\nendobj\n\
trailer\n<< /Size 6 /Root 1 0 R >>\n%%EOF\n",
        content.len()
    )
    .into_bytes()
}

/// Optional content: what a page draws once its `/OCProperties` have been
/// read.
///
/// *Added August 2026, with gap 06.* Every other fixture here would render
/// identically on a build that had never heard of 8.11, so none of them is
/// evidence about it. This one is four claims at once, and each is a
/// different branch of the visibility decision:
///
/// - the opaque red rectangle covers the whole page and is in a group `/D`
///   turns **off**. If suppression ever regresses, this fixture does not
///   merely change — it becomes a flat red page, which no minimum-ink floor
///   would catch, because the ink goes *up*;
/// - the curved wedge is in a group that is **on**, so a build that hid
///   everything marked rather than everything hidden loses it;
/// - the stroked rule is behind an OCMD with `/P /AnyOff` over one group that
///   is off and one that is on, which is the policy a naive reading inverts —
///   it is visible *because* a group is off;
/// - the form XObject carries `/OC` on the XObject dictionary itself (8.11.4.4)
///   rather than in a `BDC`, and would otherwise paint the page black.
fn optional_content_page() -> Vec<u8> {
    // Most of the ink is inside layers that are *on*, so the minimum-ink
    // floor below is an instrument with something to measure: a build that
    // hid everything marked rather than everything hidden loses three
    // quarters of the page.
    let content = "0.2 0.5 0.8 rg 5 5 m 30 45 l 55 5 l h f\n\
                   /OC /Off BDC 0.9 0.1 0.1 rg 0 0 120 80 re f EMC\n\
                   /OC /On BDC 0.1 0.7 0.2 rg 8 50 m 40 78 52 46 20 52 c h f\n\
                     0.5 0.3 0.7 rg 62 8 52 62 re f EMC\n\
                   /OC /Mixed BDC 0 0 0 RG 3 w 1 J 5 74 m 115 70 l S EMC\n\
                   q 1 0 0 1 0 0 cm /Frm Do Q";
    let form = "0 0 0 rg 0 0 120 80 re f";
    format!(
        "%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R\n\
   /OCProperties << /OCGs [5 0 R 6 0 R] /D << /OFF [5 0 R] >> >> >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 120 80]\n\
   /Resources << /Properties << /Off 5 0 R /On 6 0 R /Mixed 7 0 R >>\n\
                 /XObject << /Frm 8 0 R >> >>\n\
   /Contents 4 0 R >>\nendobj\n\
4 0 obj\n<< /Length {} >>\nstream\n{content}\nendstream\nendobj\n\
5 0 obj\n<< /Type /OCG /Name (Construction lines) >>\nendobj\n\
6 0 obj\n<< /Type /OCG /Name (Base) >>\nendobj\n\
7 0 obj\n<< /Type /OCMD /OCGs [5 0 R 6 0 R] /P /AnyOff >>\nendobj\n\
8 0 obj\n<< /Type /XObject /Subtype /Form /BBox [0 0 120 80] /OC 5 0 R\n\
   /Length {} >>\nstream\n{form}\nendstream\nendobj\n\
trailer\n<< /Size 9 /Root 1 0 R >>\n%%EOF\n",
        content.len(),
        form.len()
    )
    .into_bytes()
}

/// The samples of the image fixture: 32 x 32, three bytes each.
///
/// A ramp across in red and down in green, and a quadratic scramble in blue.
/// The ramps are what a filter has to interpolate smoothly; the blue is what
/// it has to *average*, and it is neither periodic nor linear on purpose.
///
/// Both of the obvious choices are traps, and the first one was written here
/// before it was measured. A **linear** ramp is reproduced exactly by box
/// averaging and by bilinear taps alike, at any pyramid depth, so a page of
/// gradients cannot tell one depth from another. A **checkerboard** is worse:
/// every balanced two-tap average of one is its mean, so a pyramid one level
/// short lands on the same bytes as a correct one. Both were confirmed by
/// injecting exactly that defect and watching the fingerprint not move.
///
/// A quadratic has a different mean over every window, which is the property
/// that makes the depth visible. No sample is white, so every pixel the image
/// covers counts as ink.
fn image_samples() -> Vec<u8> {
    let mut rgb = Vec::with_capacity(32 * 32 * 3);
    for y in 0..32u32 {
        for x in 0..32u32 {
            let blue = (x * x * 7 + y * y * 13 + x * y * 29) % 256;
            rgb.extend_from_slice(&[(x * 8) as u8, (y * 8) as u8, blue as u8]);
        }
    }
    rgb
}

/// Those samples as `ASCIIHexDecode` text, so the whole fixture is a `str`.
fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2 + 1);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out.push('>');
    out
}

/// Image sampling: every row of the policy matrix, on one page.
///
/// *Added August 2026, with gap 12.* No fixture here drew an image at all
/// before this, so none of them would have moved if sampling had changed —
/// and sampling had never been anything but one truncating tap per
/// destination pixel. That is the failure mode this file's own documentation
/// describes: a fingerprint is not evidence about a path no fixture reaches.
///
/// Six placements of the same 32 x 32 samples, one per branch the sampler can
/// take:
///
/// - **magnified without `/Interpolate`** — nearest, the row that looks wrong
///   and is not: 32 samples into 40 pixels, hard sample edges preserved;
/// - **magnified with it** — bilinear, the same placement of `/Im1`, which
///   differs from `/Im0` in that one key;
/// - **shrunk within 2:1** — bilinear whatever the flag says, 32 samples into
///   20 pixels;
/// - **shrunk 4:1** — one halving per axis, then the taps;
/// - **shrunk 8:1** — two, because one pyramid depth cannot demonstrate that
///   the depth is chosen rather than assumed;
/// - **rotated and magnified** — a placement whose inverse transform has all
///   four coefficients, so the `u`/`v` mapping cannot be right by accident of
///   an axis-aligned test.
fn image_page() -> Vec<u8> {
    let content = "q 40 0 0 40 5 75 cm /Im0 Do Q\n\
                   q 40 0 0 40 50 75 cm /Im1 Do Q\n\
                   q 20 0 0 20 95 90 cm /Im0 Do Q\n\
                   q 8 0 0 8 120 92 cm /Im0 Do Q\n\
                   q 4 0 0 4 140 100 cm /Im0 Do Q\n\
                   q 28.284271 28.284271 -28.284271 28.284271 40 15 cm /Im1 Do Q";
    let samples = hex(&image_samples());
    format!(
        "%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 160 120]\n\
   /Resources << /XObject << /Im0 5 0 R /Im1 6 0 R >> >> /Contents 4 0 R >>\nendobj\n\
4 0 obj\n<< /Length {} >>\nstream\n{content}\nendstream\nendobj\n\
5 0 obj\n<< /Type /XObject /Subtype /Image /Width 32 /Height 32\n\
   /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /ASCIIHexDecode\n\
   /Length {} >>\nstream\n{samples}\nendstream\nendobj\n\
6 0 obj\n<< /Type /XObject /Subtype /Image /Width 32 /Height 32\n\
   /ColorSpace /DeviceRGB /BitsPerComponent 8 /Interpolate true\n\
   /Filter /ASCIIHexDecode /Length {} >>\nstream\n{samples}\nendstream\nendobj\n\
trailer\n<< /Size 7 /Root 1 0 R >>\n%%EOF\n",
        content.len(),
        samples.len(),
        samples.len()
    )
    .into_bytes()
}

/// A JBIG2 scan: the arithmetic coder, a generic region and the polarity
/// inversion at the PDF boundary.
///
/// *Added August 2026, with gap 17.* Not one fixture above decodes a JBIG2
/// stream — the codec was a capability gate until this gap — so this is the
/// first that would move if the MQ coder, T.88's templates or the 1-is-black
/// inversion changed. That matters more here than for most paths, because the
/// MQ decoder is *shared*: gap 18 would use the same coder for JPEG 2000, and
/// a change made there that shifted a row of the Qe table would otherwise
/// have to be caught by the filter crate alone.
///
/// The bytes are ITU-T T.88 Annex H.1's second page, embedded as Annex D.3's
/// organisation is — page information segment, an arithmetically coded generic
/// region using template 0 with typical prediction, and four segments this
/// build refuses. It draws a frame two pixels thick, and it is drawn three
/// ways so the fixture covers more than one row of the sampling policy: at
/// 1:1, at a non-integer magnification, and as an `/ImageMask` in colour,
/// which is the shape a scanned page is most often given.
fn jbig2_page() -> Vec<u8> {
    let content = "q 64 0 0 56 0 64 cm /Im0 Do Q\n\
                   0.85 0.1 0.2 rg\n\
                   q 64 0 0 56 64 64 cm /Im1 Do Q\n\
                   q 101 0 0 57 13 3 cm /Im0 Do Q";
    let coded = hex(&ANNEX_H_PAGE_2);
    format!(
        "%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 128 120]\n\
   /Resources << /XObject << /Im0 5 0 R /Im1 6 0 R >> >> /Contents 4 0 R >>\nendobj\n\
4 0 obj\n<< /Length {} >>\nstream\n{content}\nendstream\nendobj\n\
5 0 obj\n<< /Type /XObject /Subtype /Image /Width 64 /Height 56\n\
   /ColorSpace /DeviceGray /BitsPerComponent 1\n\
   /Filter [/ASCIIHexDecode /JBIG2Decode] /Length {} >>\nstream\n{coded}\nendstream\nendobj\n\
6 0 obj\n<< /Type /XObject /Subtype /Image /Width 64 /Height 56 /ImageMask true\n\
   /Filter [/ASCIIHexDecode /JBIG2Decode] /Length {} >>\nstream\n{coded}\nendstream\nendobj\n\
trailer\n<< /Size 7 /Root 1 0 R >>\n%%EOF\n",
        content.len(),
        coded.len(),
        coded.len()
    )
    .into_bytes()
}

/// ITU-T T.88 Annex H.1's second page, bytes 400 to 681 of the annex's
/// datastream.
#[rustfmt::skip]
const ANNEX_H_PAGE_2: [u8; 282] = [
    0x00, 0x00, 0x00, 0x08, 0x30, 0x00, 0x02, 0x00, 0x00, 0x00, 0x13, 0x00,
    0x00, 0x00, 0x40, 0x00, 0x00, 0x00, 0x38, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x09, 0x00, 0x01,
    0x02, 0x00, 0x00, 0x00, 0x1B, 0x08, 0x00, 0x02, 0xFF, 0x00, 0x00, 0x00,
    0x02, 0x00, 0x00, 0x00, 0x02, 0x4F, 0xE7, 0x8C, 0x20, 0x0E, 0x1D, 0xC7,
    0xCF, 0x01, 0x11, 0xC4, 0xB2, 0x6F, 0xFF, 0xAC, 0x00, 0x00, 0x00, 0x0A,
    0x07, 0x40, 0x00, 0x09, 0x02, 0x00, 0x00, 0x00, 0x1F, 0x00, 0x00, 0x00,
    0x25, 0x00, 0x00, 0x00, 0x08, 0x00, 0x00, 0x00, 0x04, 0x00, 0x00, 0x00,
    0x01, 0x00, 0x0C, 0x08, 0x00, 0x00, 0x00, 0x05, 0x8D, 0x6E, 0x5A, 0x12,
    0x40, 0x85, 0xFF, 0xAC, 0x00, 0x00, 0x00, 0x0B, 0x27, 0x00, 0x02, 0x00,
    0x00, 0x00, 0x23, 0x00, 0x00, 0x00, 0x36, 0x00, 0x00, 0x00, 0x2C, 0x00,
    0x00, 0x00, 0x04, 0x00, 0x00, 0x00, 0x0B, 0x00, 0x08, 0x03, 0xFF, 0xFD,
    0xFF, 0x02, 0xFE, 0xFE, 0xFE, 0x04, 0xEE, 0xED, 0x87, 0xFB, 0xCB, 0x2B,
    0xFF, 0xAC, 0x00, 0x00, 0x00, 0x0C, 0x10, 0x01, 0x02, 0x00, 0x00, 0x00,
    0x1C, 0x06, 0x04, 0x04, 0x00, 0x00, 0x00, 0x0F, 0x90, 0x71, 0x6B, 0x6D,
    0x99, 0xA7, 0xAA, 0x49, 0x7D, 0xF2, 0xE5, 0x48, 0x1F, 0xDC, 0x68, 0xBC,
    0x6E, 0x40, 0xBB, 0xFF, 0xAC, 0x00, 0x00, 0x00, 0x0D, 0x17, 0x20, 0x0C,
    0x02, 0x00, 0x00, 0x00, 0x3E, 0x00, 0x00, 0x00, 0x20, 0x00, 0x00, 0x00,
    0x24, 0x00, 0x00, 0x00, 0x10, 0x00, 0x00, 0x00, 0x0F, 0x00, 0x02, 0x00,
    0x00, 0x00, 0x08, 0x00, 0x00, 0x00, 0x09, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x04, 0x00, 0x00, 0x00, 0x87, 0xCB, 0x82, 0x1E, 0x66,
    0xA4, 0x14, 0xEB, 0x3C, 0x4A, 0x15, 0xFA, 0xCC, 0xD6, 0xF3, 0xB1, 0x6F,
    0x4C, 0xED, 0xBF, 0xA7, 0xBF, 0xFF, 0xAC, 0x00, 0x00, 0x00, 0x0E, 0x31,
    0x00, 0x02, 0x00, 0x00, 0x00, 0x00,
];

/// JPEG 2000: the fixed-point 9/7 wavelet, the fixed-point ICT, and the
/// integer path beside them.
///
/// *Added August 2026, with gap 18a milestone 8.* Nothing above decodes a JPX
/// stream — the codec was a capability gate until milestone 7 put one on a
/// page — so this is the first fingerprint that would move if any of four
/// thousand lines of JPEG 2000 changed its answer.
///
/// **It is the fixture ruling 4 most needs, because this decoder is the only
/// one in the engine whose arithmetic was designed around it.** T.800 Table
/// F.4 specifies the 9/7's six lifting constants as decimals and G.2.2
/// specifies the ICT's four the same way, and both are computed here in
/// integers — `i32` planes at Q12, `i64` constants at Q24, every product
/// formed in `i64` and rounded back with `(p + (1 << 23)) >> 24` — precisely
/// so that a 32-bit target and a 64-bit one cannot disagree. The whole of
/// that decision is a claim about this test.
///
/// Three codestreams, because they reach different arithmetic:
///
/// - **`/Im0`, reversible 5/3 with the RCT.** Exact integer arithmetic, so it
///   cannot drift by rounding — what it covers is tier-2's packet
///   arithmetic, tier-1's context formation over the MQ coder, the tag trees,
///   dequantisation and the DC level shift, all of which the other two share.
/// - **`/Im1`, irreversible 9/7 with the ICT.** The fixed point, in both of
///   the places it lives. A constant rounded differently, a product formed at
///   a different width, or a shift that truncates where it should round moves
///   pixels here and nowhere else in this file.
/// - **`/Im2`, the same image truncated to a twentieth.** E.1.1.2's
///   reconstruction point is per *coefficient*, and on a complete code-block
///   every coefficient is known to the same depth, so this is the only one of
///   the three where `half_planes` does anything at all. Milestone 6 found
///   that defect with `opj_decompress` alone — no unit test and no `f64`
///   reference could see it — and this is a second thing that would.
///
/// The bytes are `opj_compress`'s output on this repository's own 32 x 24
/// gradient, which is a tool's output on our input and ours to commit. No
/// ISO/IEC 15444-4 conformance material is here and none ever will be.
fn jpx_page() -> Vec<u8> {
    let content = "q 48 0 0 36 4 12 cm /Im0 Do Q
                   q 48 0 0 36 56 12 cm /Im1 Do Q
                   q 48 0 0 36 108 12 cm /Im2 Do Q";
    let rct = hex(&JPX_RCT_5_3);
    let ict = hex(&JPX_ICT_9_7);
    let truncated = hex(&JPX_TRUNCATED);
    format!(
        "%PDF-1.7
1 0 obj
<< /Type /Catalog /Pages 2 0 R >>
endobj
2 0 obj
<< /Type /Pages /Count 1 /Kids [3 0 R] >>
endobj
3 0 obj
<< /Type /Page /Parent 2 0 R /MediaBox [0 0 160 60]
   /Resources << /XObject << /Im0 5 0 R /Im1 6 0 R /Im2 7 0 R >> >>
   /Contents 4 0 R >>
endobj
4 0 obj
<< /Length {} >>
stream
{content}
endstream
endobj
5 0 obj
<< /Type /XObject /Subtype /Image /Width 32 /Height 24
   /Filter [/ASCIIHexDecode /JPXDecode] /Length {} >>
stream
{rct}
endstream
endobj
6 0 obj
<< /Type /XObject /Subtype /Image /Width 32 /Height 24
   /Filter [/ASCIIHexDecode /JPXDecode] /Length {} >>
stream
{ict}
endstream
endobj
7 0 obj
<< /Type /XObject /Subtype /Image /Width 32 /Height 24
   /Filter [/ASCIIHexDecode /JPXDecode] /Length {} >>
stream
{truncated}
endstream
endobj
trailer
<< /Size 8 /Root 1 0 R >>
%%EOF
",
        content.len(),
        rct.len(),
        ict.len(),
        truncated.len()
    )
    .into_bytes()
}

/// `opj_compress -i tests/jpx/c1.ppm -o c1-2.jp2 -r 1 -n 2`: a 32 x 24 RGB
/// gradient, coded losslessly with the reversible 5/3 and the RCT.
#[rustfmt::skip]
const JPX_RCT_5_3: [u8; 673] = [
    0x00, 0x00, 0x00, 0x0C, 0x6A, 0x50, 0x20, 0x20, 0x0D, 0x0A, 0x87, 0x0A,
    0x00, 0x00, 0x00, 0x14, 0x66, 0x74, 0x79, 0x70, 0x6A, 0x70, 0x32, 0x20,
    0x00, 0x00, 0x00, 0x00, 0x6A, 0x70, 0x32, 0x20, 0x00, 0x00, 0x00, 0x2D,
    0x6A, 0x70, 0x32, 0x68, 0x00, 0x00, 0x00, 0x16, 0x69, 0x68, 0x64, 0x72,
    0x00, 0x00, 0x00, 0x18, 0x00, 0x00, 0x00, 0x20, 0x00, 0x03, 0x07, 0x07,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x0F, 0x63, 0x6F, 0x6C, 0x72, 0x01, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x00, 0x02, 0x54, 0x6A, 0x70, 0x32,
    0x63, 0xFF, 0x4F, 0xFF, 0x51, 0x00, 0x2F, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x20, 0x00, 0x00, 0x00, 0x18, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x20, 0x00, 0x00, 0x00, 0x18, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x03, 0x07, 0x01, 0x01, 0x07, 0x01,
    0x01, 0x07, 0x01, 0x01, 0xFF, 0x52, 0x00, 0x0C, 0x00, 0x00, 0x00, 0x01,
    0x01, 0x01, 0x04, 0x04, 0x00, 0x01, 0xFF, 0x5C, 0x00, 0x07, 0x40, 0x40,
    0x48, 0x48, 0x50, 0xFF, 0x64, 0x00, 0x25, 0x00, 0x01, 0x43, 0x72, 0x65,
    0x61, 0x74, 0x65, 0x64, 0x20, 0x62, 0x79, 0x20, 0x4F, 0x70, 0x65, 0x6E,
    0x4A, 0x50, 0x45, 0x47, 0x20, 0x76, 0x65, 0x72, 0x73, 0x69, 0x6F, 0x6E,
    0x20, 0x32, 0x2E, 0x35, 0x2E, 0x30, 0xFF, 0x90, 0x00, 0x0A, 0x00, 0x00,
    0x00, 0x00, 0x01, 0xD9, 0x00, 0x01, 0xFF, 0x93, 0xDF, 0x85, 0x0E, 0x12,
    0x36, 0x57, 0xB0, 0x66, 0xFA, 0xA8, 0x6C, 0xA6, 0x70, 0xE2, 0xBF, 0xAA,
    0x89, 0xEF, 0x74, 0xEA, 0x4A, 0x97, 0x7A, 0x73, 0xDF, 0x62, 0xAC, 0x35,
    0xAA, 0xB0, 0x35, 0x4D, 0xE0, 0xE8, 0x0A, 0x2E, 0xFE, 0x7C, 0x73, 0x47,
    0x2C, 0x51, 0x5C, 0xAC, 0xDB, 0x2A, 0xD5, 0x14, 0xAB, 0x70, 0xC1, 0x80,
    0xEF, 0x6E, 0xB7, 0xA6, 0x16, 0x20, 0x69, 0x69, 0xC8, 0x9B, 0xA2, 0x97,
    0xBB, 0x3C, 0x7F, 0x4F, 0x0F, 0x68, 0x70, 0x30, 0x87, 0x70, 0x32, 0xF9,
    0x8E, 0x7E, 0x81, 0xCC, 0x58, 0x49, 0x55, 0x55, 0x55, 0x55, 0x55, 0x71,
    0x22, 0xA2, 0xDA, 0x29, 0x01, 0x4B, 0x94, 0xBB, 0x91, 0x03, 0xAD, 0x06,
    0xD4, 0x12, 0x7D, 0x26, 0xC6, 0x2F, 0x79, 0xBE, 0x6F, 0x9B, 0xE6, 0xF9,
    0xC0, 0x05, 0x40, 0x85, 0x6D, 0xDE, 0x2E, 0x65, 0xE4, 0x6A, 0xA9, 0x0C,
    0xB7, 0x88, 0xF2, 0xF2, 0xF3, 0x80, 0xE8, 0x50, 0xCB, 0xF0, 0xDE, 0x17,
    0xE1, 0x7F, 0xDF, 0x83, 0xE8, 0x8C, 0x91, 0x46, 0x66, 0x53, 0xE3, 0x3A,
    0xFA, 0x04, 0x13, 0xA6, 0xE5, 0x6A, 0x11, 0x4C, 0xB3, 0x6E, 0xDC, 0x4F,
    0xF7, 0x6F, 0x38, 0xDF, 0xB3, 0x5B, 0x0B, 0x8B, 0x02, 0xDD, 0xCB, 0xC8,
    0xED, 0x19, 0x82, 0xE1, 0xB7, 0xC8, 0x1A, 0xEB, 0xF0, 0x96, 0xF6, 0x79,
    0xC9, 0x2D, 0x90, 0xA0, 0x75, 0xBC, 0xE4, 0xA9, 0xB2, 0x53, 0x39, 0xF8,
    0xFC, 0x35, 0xF2, 0x46, 0x02, 0x87, 0xDE, 0xC5, 0x6D, 0xD7, 0xC2, 0x12,
    0x1F, 0x1E, 0x5F, 0xFC, 0x5B, 0x63, 0xC9, 0xF6, 0x75, 0x66, 0x1E, 0x3A,
    0xC0, 0xCB, 0xA9, 0x2C, 0x7F, 0xD2, 0x4D, 0x49, 0x90, 0x00, 0x00, 0x00,
    0x00, 0x2C, 0x83, 0xCC, 0x09, 0xA9, 0x32, 0x00, 0x00, 0x00, 0x00, 0x05,
    0x90, 0x75, 0xF0, 0x32, 0xF7, 0xF9, 0x06, 0x62, 0x00, 0x12, 0xC0, 0x92,
    0x7B, 0xB7, 0xF3, 0x81, 0x9A, 0xCC, 0xCC, 0xC9, 0xF4, 0xBF, 0xDF, 0x85,
    0x14, 0x3C, 0x01, 0x79, 0x7B, 0x4C, 0xE1, 0x9F, 0xB0, 0x52, 0xDD, 0x13,
    0x83, 0xFB, 0x0D, 0xA8, 0xC0, 0x96, 0xEF, 0xC4, 0xD2, 0xCC, 0x6B, 0x1C,
    0x20, 0xA8, 0x65, 0xA3, 0x05, 0xF9, 0xB4, 0xD6, 0x5D, 0xAC, 0xA6, 0x68,
    0xBF, 0x8A, 0x09, 0xB7, 0x2F, 0x68, 0xFB, 0x5C, 0xA3, 0x52, 0x95, 0xFB,
    0xC3, 0x41, 0xF8, 0xAB, 0xE2, 0x4E, 0xA6, 0x5F, 0xAC, 0xF9, 0xEA, 0x1F,
    0x0D, 0xF8, 0x1B, 0x1A, 0x81, 0x8A, 0xBA, 0x95, 0xEA, 0x78, 0x12, 0x1B,
    0x7D, 0x6D, 0x7C, 0x52, 0x2C, 0x8D, 0xE6, 0x66, 0x66, 0x71, 0x33, 0x42,
    0x42, 0xF7, 0x54, 0xE3, 0x2C, 0x33, 0xBB, 0xF9, 0x99, 0x92, 0x60, 0x6B,
    0xDB, 0xD0, 0x90, 0xB1, 0x1E, 0xC3, 0xC0, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x60, 0x18, 0xFB, 0x0B, 0x80, 0x00, 0x00, 0x00, 0x00, 0x00, 0x29, 0xA9,
    0x73, 0x52, 0x79, 0x33, 0x83, 0xC7, 0x83, 0xF2, 0x4E, 0x59, 0x35, 0x99,
    0x99, 0x94, 0xA3, 0x82, 0x7F, 0x01, 0x3D, 0xC0, 0x3A, 0x24, 0x07, 0xC2,
    0x28, 0x5F, 0xA7, 0xC7, 0xBF, 0x8C, 0xA4, 0x29, 0x5D, 0x9F, 0xC0, 0x7C,
    0x22, 0xC0, 0x7C, 0x22, 0x80, 0x5F, 0xA7, 0xC5, 0x46, 0x7F, 0x8C, 0x8E,
    0xA9, 0x1D, 0x9F, 0xC0, 0xF9, 0x02, 0xC0, 0xF9, 0x04, 0x00, 0x5F, 0xA7,
    0xC5, 0x46, 0xBF, 0x8C, 0x8E, 0xA8, 0xFF, 0x78, 0x8C, 0xCC, 0x1F, 0xFF,
    0xD9,
];

/// The same image with `-I`, so the irreversible 9/7 and the ICT — which is
/// the pair the fixed-point decision was made for.
#[rustfmt::skip]
const JPX_ICT_9_7: [u8; 725] = [
    0x00, 0x00, 0x00, 0x0C, 0x6A, 0x50, 0x20, 0x20, 0x0D, 0x0A, 0x87, 0x0A,
    0x00, 0x00, 0x00, 0x14, 0x66, 0x74, 0x79, 0x70, 0x6A, 0x70, 0x32, 0x20,
    0x00, 0x00, 0x00, 0x00, 0x6A, 0x70, 0x32, 0x20, 0x00, 0x00, 0x00, 0x2D,
    0x6A, 0x70, 0x32, 0x68, 0x00, 0x00, 0x00, 0x16, 0x69, 0x68, 0x64, 0x72,
    0x00, 0x00, 0x00, 0x18, 0x00, 0x00, 0x00, 0x20, 0x00, 0x03, 0x07, 0x07,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x0F, 0x63, 0x6F, 0x6C, 0x72, 0x01, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x00, 0x02, 0x88, 0x6A, 0x70, 0x32,
    0x63, 0xFF, 0x4F, 0xFF, 0x51, 0x00, 0x2F, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x20, 0x00, 0x00, 0x00, 0x18, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x20, 0x00, 0x00, 0x00, 0x18, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x03, 0x07, 0x01, 0x01, 0x07, 0x01,
    0x01, 0x07, 0x01, 0x01, 0xFF, 0x52, 0x00, 0x0C, 0x00, 0x00, 0x00, 0x01,
    0x01, 0x01, 0x04, 0x04, 0x00, 0x00, 0xFF, 0x5C, 0x00, 0x0B, 0x42, 0x48,
    0x24, 0x57, 0xD3, 0x57, 0xD3, 0x57, 0x62, 0xFF, 0x64, 0x00, 0x25, 0x00,
    0x01, 0x43, 0x72, 0x65, 0x61, 0x74, 0x65, 0x64, 0x20, 0x62, 0x79, 0x20,
    0x4F, 0x70, 0x65, 0x6E, 0x4A, 0x50, 0x45, 0x47, 0x20, 0x76, 0x65, 0x72,
    0x73, 0x69, 0x6F, 0x6E, 0x20, 0x32, 0x2E, 0x35, 0x2E, 0x30, 0xFF, 0x90,
    0x00, 0x0A, 0x00, 0x00, 0x00, 0x00, 0x02, 0x09, 0x00, 0x01, 0xFF, 0x93,
    0xCF, 0xC2, 0xB1, 0x11, 0x50, 0x4F, 0x95, 0xA6, 0x9E, 0xA1, 0x94, 0x82,
    0x06, 0xD6, 0xDA, 0x20, 0x90, 0x05, 0xD5, 0x8E, 0x6C, 0xFA, 0x63, 0x4B,
    0x07, 0x13, 0xCB, 0x1C, 0x3B, 0x60, 0x6A, 0x8C, 0x1C, 0xA7, 0x0B, 0xFE,
    0x1C, 0x16, 0x00, 0x26, 0xFE, 0x29, 0x40, 0xCE, 0xE4, 0x34, 0x6C, 0x91,
    0xDF, 0xBB, 0xA3, 0x79, 0x19, 0xE2, 0x75, 0xCF, 0xEB, 0x31, 0xA9, 0xA6,
    0x50, 0xDC, 0xDE, 0xCF, 0xD2, 0x07, 0x7B, 0x56, 0x76, 0x7E, 0x94, 0x90,
    0x1A, 0xC6, 0xB6, 0x1D, 0xB9, 0xC9, 0x3D, 0x05, 0x82, 0x44, 0xDE, 0x7E,
    0xD1, 0xE1, 0xC9, 0x3C, 0x75, 0x62, 0xD4, 0x20, 0xD5, 0x87, 0xA1, 0xA9,
    0xE4, 0x15, 0x88, 0x45, 0x15, 0x29, 0xB2, 0x3F, 0x8F, 0x12, 0xBF, 0xF7,
    0x1A, 0x05, 0x7C, 0xF3, 0xD6, 0x7C, 0x1A, 0xDC, 0x05, 0xAD, 0x56, 0x4E,
    0x89, 0xDB, 0x06, 0x08, 0x78, 0x74, 0x61, 0x29, 0x12, 0x93, 0x24, 0x0C,
    0x56, 0xED, 0x83, 0x58, 0x34, 0x0E, 0x62, 0xC4, 0x2F, 0x8B, 0x2E, 0x64,
    0x62, 0x6F, 0x79, 0xD7, 0xF3, 0xCE, 0xA5, 0x5D, 0x25, 0x94, 0x20, 0x50,
    0x02, 0x8B, 0xFF, 0x7D, 0x60, 0x1F, 0xF4, 0xAE, 0x00, 0x77, 0x1E, 0xDB,
    0xEB, 0x03, 0xAD, 0x6E, 0x7A, 0x73, 0x09, 0xB2, 0x48, 0x56, 0x0B, 0x6B,
    0xC3, 0xEA, 0x71, 0x55, 0xA6, 0x47, 0x29, 0xF0, 0x78, 0x45, 0x8B, 0xEF,
    0xB5, 0x95, 0xC4, 0x8E, 0x86, 0xDA, 0xD2, 0xE7, 0xFC, 0x60, 0x63, 0x03,
    0x64, 0xBE, 0x15, 0x88, 0x34, 0x1C, 0x19, 0x6D, 0x96, 0x6F, 0xCC, 0xF9,
    0x47, 0x8C, 0x22, 0x89, 0xD2, 0x4F, 0x34, 0xDA, 0x77, 0x0A, 0xA9, 0x39,
    0xD5, 0x61, 0x39, 0xE8, 0x62, 0xA2, 0x35, 0x90, 0x3F, 0x97, 0xD7, 0x55,
    0xF1, 0x03, 0x5B, 0xF3, 0x60, 0x00, 0x60, 0x7A, 0xA5, 0x15, 0xBA, 0x43,
    0xD3, 0xE5, 0x68, 0xEA, 0x7C, 0x44, 0x90, 0x70, 0x1D, 0x33, 0x46, 0x23,
    0x6B, 0x50, 0x85, 0xF8, 0x60, 0x01, 0x9A, 0x2D, 0x18, 0x09, 0xA8, 0x37,
    0xA7, 0x7C, 0xF9, 0x56, 0x72, 0x6D, 0xC5, 0x40, 0xC5, 0xA4, 0x60, 0xDC,
    0x45, 0x18, 0x4B, 0x18, 0xE5, 0x53, 0x3B, 0x23, 0xCF, 0xC2, 0xA8, 0x46,
    0x3B, 0x66, 0xF3, 0xF4, 0x58, 0xC3, 0x51, 0x57, 0x5E, 0x31, 0x1D, 0xF1,
    0x71, 0x92, 0x11, 0x3C, 0xBB, 0xA1, 0x27, 0x04, 0xE1, 0x08, 0xFE, 0x37,
    0xED, 0x77, 0xBF, 0x6C, 0x67, 0xE3, 0xEB, 0x20, 0x49, 0x18, 0x17, 0xF5,
    0xD8, 0x40, 0x73, 0xF4, 0x2E, 0xFC, 0xBB, 0xF2, 0x2D, 0xB8, 0x13, 0xC7,
    0xD9, 0xD4, 0xAF, 0x3D, 0xE4, 0xB2, 0x98, 0x58, 0x9D, 0x7D, 0xFD, 0x86,
    0xD8, 0xFD, 0xA4, 0x4D, 0x9B, 0xAB, 0x1D, 0x2B, 0x1E, 0x78, 0x7D, 0x74,
    0x44, 0x12, 0x8B, 0x82, 0xE4, 0xA4, 0x59, 0x5B, 0xAC, 0x54, 0x90, 0x91,
    0xCC, 0x55, 0x60, 0x4D, 0xD7, 0x23, 0x95, 0x04, 0x4A, 0xD6, 0xC3, 0xC7,
    0xA1, 0x88, 0x63, 0x92, 0x84, 0x33, 0x3E, 0x10, 0xD4, 0xCA, 0x54, 0xB5,
    0x22, 0xF2, 0x9E, 0x97, 0xC8, 0xB1, 0x40, 0x6F, 0xF5, 0x67, 0xB3, 0x59,
    0x32, 0xB1, 0x87, 0xAE, 0x44, 0x87, 0x58, 0x43, 0xB7, 0x07, 0x12, 0x01,
    0xFD, 0x37, 0x05, 0x3D, 0x18, 0xF4, 0xD6, 0x5E, 0x41, 0x43, 0xF9, 0xC1,
    0x9F, 0x8F, 0x0A, 0x73, 0xFF, 0x11, 0x66, 0x38, 0x55, 0xED, 0x60, 0x49,
    0x25, 0x5F, 0x5B, 0x3A, 0x1D, 0x6C, 0x09, 0xBB, 0x24, 0xA6, 0x18, 0xC0,
    0x1D, 0x12, 0x01, 0xF0, 0x90, 0x5F, 0xA7, 0xC5, 0x3F, 0x8C, 0xA4, 0x29,
    0x3D, 0x99, 0x7B, 0x52, 0x0F, 0xA0, 0x04, 0x60, 0x8C, 0x8E, 0xA7, 0xC0,
    0x1D, 0x12, 0x00, 0xE8, 0xC0, 0x5F, 0xA7, 0xC7, 0xBF, 0x8C, 0x8E, 0xA9,
    0x19, 0x78, 0x3F, 0xFF, 0xD9,
];

/// The same image again at `-q 20` and truncated to a twentieth, so its
/// code-blocks stop part way through a bit-plane and E.1.1.2's reconstruction
/// point has to be spent per coefficient rather than per block.
#[rustfmt::skip]
const JPX_TRUNCATED: [u8; 246] = [
    0x00, 0x00, 0x00, 0x0C, 0x6A, 0x50, 0x20, 0x20, 0x0D, 0x0A, 0x87, 0x0A,
    0x00, 0x00, 0x00, 0x14, 0x66, 0x74, 0x79, 0x70, 0x6A, 0x70, 0x32, 0x20,
    0x00, 0x00, 0x00, 0x00, 0x6A, 0x70, 0x32, 0x20, 0x00, 0x00, 0x00, 0x2D,
    0x6A, 0x70, 0x32, 0x68, 0x00, 0x00, 0x00, 0x16, 0x69, 0x68, 0x64, 0x72,
    0x00, 0x00, 0x00, 0x18, 0x00, 0x00, 0x00, 0x20, 0x00, 0x03, 0x07, 0x07,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x0F, 0x63, 0x6F, 0x6C, 0x72, 0x01, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x00, 0x00, 0xA9, 0x6A, 0x70, 0x32,
    0x63, 0xFF, 0x4F, 0xFF, 0x51, 0x00, 0x2F, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x20, 0x00, 0x00, 0x00, 0x18, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x20, 0x00, 0x00, 0x00, 0x18, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x03, 0x07, 0x01, 0x01, 0x07, 0x01,
    0x01, 0x07, 0x01, 0x01, 0xFF, 0x52, 0x00, 0x0C, 0x00, 0x00, 0x00, 0x01,
    0x01, 0x01, 0x04, 0x04, 0x00, 0x00, 0xFF, 0x5C, 0x00, 0x0B, 0x42, 0x48,
    0x24, 0x57, 0xD3, 0x57, 0xD3, 0x57, 0x62, 0xFF, 0x64, 0x00, 0x25, 0x00,
    0x01, 0x43, 0x72, 0x65, 0x61, 0x74, 0x65, 0x64, 0x20, 0x62, 0x79, 0x20,
    0x4F, 0x70, 0x65, 0x6E, 0x4A, 0x50, 0x45, 0x47, 0x20, 0x76, 0x65, 0x72,
    0x73, 0x69, 0x6F, 0x6E, 0x20, 0x32, 0x2E, 0x35, 0x2E, 0x30, 0xFF, 0x90,
    0x00, 0x0A, 0x00, 0x00, 0x00, 0x00, 0x00, 0x2A, 0x00, 0x01, 0xFF, 0x93,
    0xCA, 0xB0, 0x11, 0x50, 0x4F, 0x95, 0xA6, 0x9E, 0xA1, 0x94, 0x82, 0x06,
    0xD6, 0x80, 0xCA, 0x90, 0x46, 0x3B, 0x66, 0xF3, 0xF4, 0x58, 0xC3, 0x51,
    0x57, 0x80, 0x80, 0x80, 0xFF, 0xD9,
];

/// Blend modes, whose integer arithmetic is new and whose whole reason for
/// being integer is this property.
fn blend_page() -> Vec<u8> {
    let content = "0.3 0.6 0.2 rg 0 0 60 60 re f\n\
                   /GS0 gs\n\
                   0.8 0.2 0.5 rg 20 20 60 60 re f";
    format!(
        "%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 80 80]\n\
   /Resources << /ExtGState << /GS0 << /BM /SoftLight /ca 0.7 >> >> >>\n\
   /Contents 4 0 R >>\nendobj\n\
4 0 obj\n<< /Length {} >>\nstream\n{content}\nendstream\nendobj\n\
trailer\n<< /Size 5 /Root 1 0 R >>\n%%EOF\n",
        content.len()
    )
    .into_bytes()
}

/// Transparency groups and a soft mask: what clause 11 does beyond constant
/// alpha and the blend modes.
///
/// *Added August 2026, with gap 11.* Not one fixture above has a `/Group` or
/// an ExtGState `/SMask`, so every one of them renders identically on a build
/// that has never heard of 11.4 or 11.6 — which is the failure this file's own
/// documentation describes, and it applied to the whole of group compositing
/// while group compositing was being written.
///
/// Five things here are in no other fixture, and each is a different branch of
/// the compositing arithmetic:
///
/// - a **non-isolated** group at `ca 0.5` under `Multiply` over a coloured
///   bar, so the backdrop is composited in, blended against, and removed again
///   by 11.4.7.2 — the removal term is non-zero only because the group's own
///   alpha is partial, which is what makes this fixture able to see it;
/// - two overlapping shapes inside that group, so the seam that per-element
///   alpha produces would move the hash;
/// - a **knockout** group whose two half-opaque shapes overlap, so 11.4.5's
///   restore runs on real coverage rather than on a rectangle;
/// - a `/Luminosity` soft mask whose group is an axial **shading**, giving a
///   different mask value in almost every column — a mask made of one flat
///   grey would be reproduced by a great many wrong implementations;
/// - a `/TR` on that mask, applied to the backdrop as well as to the group.
///
/// The mask's `/BC` is deliberately absent, so the region outside its group's
/// bounding box is the black default and the red bar is *cut off* there. That
/// is ink the page does not have: under-suppression adds it back, which no
/// minimum-ink floor can catch and the hash catches immediately.
fn transparency_page() -> Vec<u8> {
    let content = "0.2 0.7 0.4 rg 0 0 120 26 re f\n\
                   q /GA gs /Grp Do Q\n\
                   q /GB gs /Knock Do Q\n\
                   q /GM gs 0.9 0.2 0.1 rg 0 30 120 46 re f Q";
    // `/GH` inside the group is what makes 11.4.7.2 visible here: the
    // removal term is `a0/agn - a0`, which is exactly zero when the group
    // painted opaquely, so a fixture whose contents are opaque cannot see
    // backdrop removal at all. Measured, not assumed -- the first draft of
    // this page had no `/GH` here and deleting the removal step did not move
    // its hash.
    let grouped = "/GH gs 0 0 0.9 rg 6 4 34 34 re f 0.9 0.6 0 rg 20 14 34 34 re f";
    let knocked = "/GH gs 0.1 0.1 0.1 rg 62 4 34 34 re f 78 14 34 34 re f";
    let mask = "q 0 30 120 46 re W n /Sh0 sh Q";
    format!(
        "%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 120 80]\n\
   /Resources << /XObject << /Grp 5 0 R /Knock 6 0 R >>\n\
                 /Shading << /Sh0 9 0 R >>\n\
                 /ExtGState << /GA << /ca 0.5 /BM /Multiply >>\n\
                               /GB << /ca 1 /BM /Normal /SMask /None >>\n\
                               /GH << /ca 0.5 >>\n\
                               /GM << /SMask << /S /Luminosity /G 7 0 R\n\
                                  /TR 8 0 R >> >> >> >>\n\
   /Contents 4 0 R >>\nendobj\n\
4 0 obj\n<< /Length {} >>\nstream\n{content}\nendstream\nendobj\n\
5 0 obj\n<< /Type /XObject /Subtype /Form /BBox [0 0 58 56]\n\
   /Group << /S /Transparency /I false /K false >>\n\
   /Length {} >>\nstream\n{grouped}\nendstream\nendobj\n\
6 0 obj\n<< /Type /XObject /Subtype /Form /BBox [58 0 118 56]\n\
   /Group << /S /Transparency /I true /K true >>\n\
   /Length {} >>\nstream\n{knocked}\nendstream\nendobj\n\
7 0 obj\n<< /Type /XObject /Subtype /Form /BBox [10 30 110 76]\n\
   /Group << /S /Transparency /CS /DeviceGray >>\n\
   /Length {} >>\nstream\n{mask}\nendstream\nendobj\n\
8 0 obj\n<< /FunctionType 2 /Domain [0 1] /C0 [0] /C1 [1] /N 2 >>\nendobj\n\
9 0 obj\n<< /ShadingType 2 /ColorSpace /DeviceGray /Coords [8 0 112 0]\n\
   /Function << /FunctionType 2 /Domain [0 1] /C0 [0] /C1 [1] /N 1 >>\n\
   /Extend [true true] >>\nendobj\n\
trailer\n<< /Size 10 /Root 1 0 R >>\n%%EOF\n",
        content.len(),
        grouped.len(),
        knocked.len(),
        mask.len()
    )
    .into_bytes()
}

/// Tiling patterns: a lattice of cells rasterised once and blitted, as a fill
/// and as a stroke, coloured and uncoloured.
///
/// *Added August 2026, with gap 09.* The `pattern` fixture above is a
/// `PatternType 2` shading and reaches none of this — a shading pattern is
/// evaluated per pixel through an inverse transform, where a tiling pattern is
/// an offscreen buffer composited at integer offsets. Six things here are in
/// no other fixture:
///
/// - a **lattice**, so the range arithmetic and its rounding to device pixels
///   are in the hash rather than only the one cell;
/// - a rotated pattern `/Matrix`, so every lattice offset is a vector with all
///   four coefficients in it and the cell's own device rectangle is the hull
///   of a rotated quad;
/// - a `/XStep` and `/YStep` that are **not** the `/BBox`, one wider and one
///   narrower, so both the gap and the overlap are measured;
/// - the cell clipped to its `/BBox` while its content deliberately overshoots
///   it, which is how a real hatch joins;
/// - a **stroked** outline filled with a lattice, under a paint-time CTM that
///   is not the identity, so 8.7.3.1's anchoring is pinned as bytes on the
///   route gap 07 opened and could not test;
/// - a `PaintType 2` cell, taking its colour from the `SCN` operands on the
///   **stroking** slot — the one thing in this engine that had never been
///   rendered at all.
fn tiling_page() -> Vec<u8> {
    let content = "/Pattern cs /P0 scn\n\
                   6 6 m 108 6 l 108 50 l 40 50 l h f\n\
                   /Cs1 CS 0.1 0.3 0.9 /P1 SCN 7 w 1 J 1 j\n\
                   q 1.25 0 0 1.25 4 4 cm\n\
                   6 46 m 30 60 60 40 86 56 c S\n\
                   Q";
    // The cell overshoots its box on every side, which the `/BBox` clip takes
    // back: without it the overshoot lands in the gap the 11 pt step leaves.
    let coloured = "0.9 0.2 0.1 rg -2 -2 8 12 re f\n\
                    0 0.5 0.2 rg 4 4 8 8 re f";
    // Uncoloured: these colour operators mean nothing (8.7.3.3), and if they
    // ever start meaning something this hash moves.
    let uncoloured = "0 1 0 rg 0 0 3 7 re f 1 1 0 rg 3 3 4 4 re f";
    format!(
        "%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 120 80]\n\
   /Resources << /Pattern << /P0 5 0 R /P1 6 0 R >>\n\
                 /ColorSpace << /Cs1 [/Pattern /DeviceRGB] >> >>\n\
   /Contents 4 0 R >>\nendobj\n\
4 0 obj\n<< /Length {} >>\nstream\n{content}\nendstream\nendobj\n\
5 0 obj\n<< /PatternType 1 /PaintType 1 /TilingType 1\n\
   /BBox [0 0 10 10] /XStep 11 /YStep 8\n\
   /Matrix [0.9659 0.2588 -0.2588 0.9659 3 -5]\n\
   /Resources << >> /Length {} >>\nstream\n{coloured}\nendstream\nendobj\n\
6 0 obj\n<< /PatternType 1 /PaintType 2 /TilingType 1\n\
   /BBox [0 0 7 7] /XStep 5 /YStep 6\n\
   /Matrix [1 0 0 1 -2 1]\n\
   /Resources << >> /Length {} >>\nstream\n{uncoloured}\nendstream\nendobj\n\
trailer\n<< /Size 7 /Root 1 0 R >>\n%%EOF\n",
        content.len(),
        coloured.len(),
        uncoloured.len()
    )
    .into_bytes()
}

/// Packs values of a fixed bit width, most significant bit first — the layout
/// 8.7.4.5.5 gives a mesh shading's vertex stream.
struct Packed {
    data: Vec<u8>,
    bit: u32,
}

impl Packed {
    fn new() -> Packed {
        Packed {
            data: Vec::new(),
            bit: 0,
        }
    }

    fn push(&mut self, value: u64, bits: u32) -> &mut Packed {
        for index in (0..bits).rev() {
            if self.bit == 0 {
                self.data.push(0);
            }
            if let Some(byte) = self.data.last_mut() {
                *byte |= (((value >> index) & 1) as u8) << (7 - self.bit);
            }
            self.bit = (self.bit + 1) % 8;
        }
        self
    }

    /// A fraction of the way through a `/Decode` range, at the given width.
    fn ratio(&mut self, value: f64, bits: u32) -> &mut Packed {
        let top = ((1u64 << bits) - 1) as f64;
        self.push((value.clamp(0.0, 1.0) * top).round() as u64, bits)
    }

    /// 8.7.4.5.5 pads each vertex of a type 4 stream to a byte boundary, and
    /// 8.7.4.5.7 each patch of a type 6 or 7 one.
    fn align(&mut self) -> &mut Packed {
        self.bit = 0;
        self
    }
}

/// The four mesh streams of [`mesh_page`], as `ASCIIHexDecode` text.
///
/// Each is a different corner of 8.7.4.5.5 to 8.7.4.5.8, and between them they
/// use every packed width class the spec allows: one that is a whole byte, one
/// that is two, one that is neither (12 bits), and flag widths of 8, 4 and 2.
struct MeshStreams {
    free_form: String,
    lattice: String,
    coons: String,
    tensor: String,
}

fn mesh_streams() -> MeshStreams {
    // Type 4, 16-bit coordinates, three `/DeviceRGB` components, and all three
    // edge flags. A fan: the first triangle by flag 0, then two continuations
    // by flag 2, which keep the *first* and third vertices and so sweep round
    // a shared corner, and finally one by flag 1, which keeps the second and
    // third and lands a triangle overlapping the fan. The fan covers its band
    // exactly; the overlap is there so the non-zero accumulation has somewhere
    // to reach a winding of two.
    let mut free_form = Packed::new();
    let vertices: [(u64, f64, f64, [f64; 3]); 6] = [
        (0, 0.0, 0.0, [0.90, 0.15, 0.10]),
        (0, 40.0, 0.0, [0.15, 0.85, 0.25]),
        (0, 40.0, 40.0, [0.20, 0.30, 0.95]),
        (2, 40.0, 80.0, [0.95, 0.85, 0.15]),
        (2, 0.0, 80.0, [0.10, 0.55, 0.60]),
        (1, 20.0, 60.0, [0.55, 0.10, 0.70]),
    ];
    for (flag, x, y, rgb) in vertices {
        free_form.push(flag, 8);
        free_form.ratio(x / 120.0, 16).ratio(y / 80.0, 16);
        for component in rgb {
            free_form.ratio(component, 8);
        }
        free_form.align();
    }

    // Type 5: no flags at all, 16-bit *components* through a `/Function`, so
    // each vertex carries one parametric value rather than a colour. The
    // interior row is deliberately off the grid, so the cells are not
    // rectangles and the barycentric weights are not axis-aligned.
    let mut lattice = Packed::new();
    let rows: [[(f64, f64); 4]; 3] = [
        [(40.0, 0.0), (53.0, 0.0), (67.0, 0.0), (80.0, 0.0)],
        [(40.0, 40.0), (56.0, 33.0), (64.0, 46.0), (80.0, 40.0)],
        [(40.0, 80.0), (53.0, 80.0), (67.0, 80.0), (80.0, 80.0)],
    ];
    for (row, columns) in rows.iter().enumerate() {
        for (column, (x, y)) in columns.iter().enumerate() {
            // Neither linear nor periodic across the lattice: a linear ramp is
            // reproduced by almost any wrong interpolation, which is what gap
            // 12 found the hard way in the image fixture.
            let t = ((column * 5 + row * 7) % 11) as f64 / 10.0;
            lattice.ratio(x / 120.0, 8).ratio(y / 80.0, 8).ratio(t, 16);
        }
    }

    // Type 6: a Coons patch with two bowed edges, in a `/Separation` whose
    // tint transform is cubic — so the colour at the middle of the patch is
    // 87 per cent of the way to one end rather than halfway, and interpolating
    // in RGB instead moves it a long way. Four-bit flags.
    let mut coons = Packed::new();
    coons.push(0, 4);
    let patch: [(f64, f64); 12] = [
        (80.0, 0.0),
        (76.0, 30.0),
        (84.0, 54.0),
        (80.0, 80.0),
        (93.0, 66.0),
        (107.0, 90.0),
        (120.0, 80.0),
        (116.0, 52.0),
        (124.0, 26.0),
        (120.0, 0.0),
        (107.0, 14.0),
        (93.0, -10.0),
    ];
    for (x, y) in patch {
        coons.ratio(x / 120.0, 8).ratio(y / 80.0, 8);
    }
    for tint in [0.05, 0.95, 0.40, 0.70] {
        coons.ratio(tint, 8);
    }
    coons.align();

    // Type 7: a tensor patch whose four internal control points are dragged
    // well off the flat grid, in `/DeviceCMYK` — four components — at twelve
    // bits per coordinate, which is the width class that is not a whole number
    // of bytes, with four-bit components and two-bit flags.
    let mut tensor = Packed::new();
    tensor.push(0, 2);
    let boundary: [(f64, f64); 12] = [
        (4.0, 4.0),
        (0.0, 28.0),
        (8.0, 52.0),
        (4.0, 76.0),
        (42.0, 80.0),
        (78.0, 72.0),
        (116.0, 76.0),
        (120.0, 52.0),
        (112.0, 28.0),
        (116.0, 4.0),
        (78.0, 8.0),
        (42.0, 0.0),
    ];
    let interior: [(f64, f64); 4] = [(20.0, 60.0), (36.0, 18.0), (96.0, 62.0), (88.0, 12.0)];
    for (x, y) in boundary.into_iter().chain(interior) {
        tensor.ratio(x / 120.0, 12).ratio(y / 80.0, 12);
    }
    for cmyk in [
        [0.10, 0.80, 0.90, 0.00],
        [0.90, 0.20, 0.10, 0.10],
        [0.20, 0.10, 0.85, 0.05],
        [0.75, 0.70, 0.00, 0.20],
    ] {
        for component in cmyk {
            tensor.ratio(component, 4);
        }
    }
    tensor.align();

    MeshStreams {
        free_form: hex(&free_form.data),
        lattice: hex(&lattice.data),
        coons: hex(&coons.data),
        tensor: hex(&tensor.data),
    }
}

/// Mesh shadings: all four types, on one page (8.7.4.5.5 to 8.7.4.5.8).
///
/// *Added August 2026, with gap 10.* Not one of the ten fixtures above draws a
/// mesh — the types were a capability gate until this gap — so every one of
/// them renders identically on a build that has never heard of a Gouraud
/// triangle. This file's own documentation names that failure: a fingerprint
/// is not evidence about a path no fixture reaches.
///
/// Seven things here are in no other fixture, and each is a different branch:
///
/// - a **type 4** free-form strip carrying all three edge flags, so the
///   continuation rule of 8.7.4.5.5 is in the hash rather than only the
///   vertices — a flag read as the other one still draws a mesh, hinged
///   elsewhere;
/// - a **type 5** lattice through a `/Function`, so the parametric form and
///   the direct-component form are both covered, with an interior row off the
///   grid so no cell is a rectangle;
/// - a **type 6** Coons patch with bowed boundaries, in a `/Separation` whose
///   tint transform is **cubic** — which is what makes this fixture able to
///   see colour interpolated in RGB instead of in the shading's own space. A
///   linear space could not: the two orders agree everywhere on a straight
///   line, which is the trap gap 12 recorded for the image fixture;
/// - a **type 7** tensor patch whose four internal control points are dragged
///   off the flat grid, so a build that recomputed them by 8.7.4.5.7's Coons
///   formula would move;
/// - the **subdivision count**, which is chosen from the device transform, so
///   the patch grid is in these bytes and a step count that came out one
///   different on another target would show here and nowhere else;
/// - a **shading pattern over a mesh**, filling a path under a rotated
///   `/Matrix`, which is the route an Illustrator gradient mesh actually takes
///   into a file;
/// - every packed width class the spec allows: 16 bits per coordinate, 12 bits
///   (which is not a whole number of bytes), 16 bits per component, 4 bits per
///   component, and flag widths of 8, 4 and 2.
fn mesh_page() -> Vec<u8> {
    let streams = mesh_streams();
    let content = "q 0 0 40 80 re W n /Sh4 sh Q\n\
                   q 40 0 40 80 re W n /Sh5 sh Q\n\
                   q 80 0 40 80 re W n /Sh6 sh Q\n\
                   /Pattern cs /P0 scn\n\
                   q 1.1 0 0 1.1 2 2 cm\n\
                   14 10 m 88 18 l 80 58 l 26 54 l h f\n\
                   Q";
    format!(
        "%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 120 80]\n\
   /Resources << /Shading << /Sh4 5 0 R /Sh5 6 0 R /Sh6 7 0 R >>\n\
                 /Pattern << /P0 8 0 R >> >>\n\
   /Contents 4 0 R >>\nendobj\n\
4 0 obj\n<< /Length {} >>\nstream\n{content}\nendstream\nendobj\n\
5 0 obj\n<< /ShadingType 4 /ColorSpace /DeviceRGB /BitsPerCoordinate 16\n\
   /BitsPerComponent 8 /BitsPerFlag 8 /Decode [0 120 0 80 0 1 0 1 0 1]\n\
   /Filter /ASCIIHexDecode /Length {} >>\nstream\n{}\nendstream\nendobj\n\
6 0 obj\n<< /ShadingType 5 /ColorSpace /DeviceRGB /VerticesPerRow 4\n\
   /BitsPerCoordinate 8 /BitsPerComponent 16 /Decode [0 120 0 80 0 1]\n\
   /Function << /FunctionType 2 /Domain [0 1] /C0 [0.05 0.20 0.50]\n\
                /C1 [0.95 0.60 0.10] /N 2 >>\n\
   /Filter /ASCIIHexDecode /Length {} >>\nstream\n{}\nendstream\nendobj\n\
7 0 obj\n<< /ShadingType 6 /BitsPerCoordinate 8 /BitsPerComponent 8\n\
   /BitsPerFlag 4 /Decode [0 120 0 80 0 1]\n\
   /ColorSpace [/Separation /Ink /DeviceRGB\n\
     << /FunctionType 2 /Domain [0 1] /C0 [0.95 0.90 0.80]\n\
        /C1 [0.10 0.15 0.45] /N 3 >>]\n\
   /Filter /ASCIIHexDecode /Length {} >>\nstream\n{}\nendstream\nendobj\n\
8 0 obj\n<< /PatternType 2 /Matrix [0.866 0.5 -0.5 0.866 24 -14]\n\
   /Shading 9 0 R >>\nendobj\n\
9 0 obj\n<< /ShadingType 7 /ColorSpace /DeviceCMYK /BitsPerCoordinate 12\n\
   /BitsPerComponent 4 /BitsPerFlag 2\n\
   /Decode [0 120 0 80 0 1 0 1 0 1 0 1]\n\
   /Filter /ASCIIHexDecode /Length {} >>\nstream\n{}\nendstream\nendobj\n\
trailer\n<< /Size 10 /Root 1 0 R >>\n%%EOF\n",
        content.len(),
        streams.free_form.len(),
        streams.free_form,
        streams.lattice.len(),
        streams.lattice,
        streams.coons.len(),
        streams.coons,
        streams.tensor.len(),
        streams.tensor,
    )
    .into_bytes()
}

/// A comic archive, whose document is **synthesised at open** rather than
/// parsed from the bytes handed in.
///
/// *Added August 2026, with gap 29 milestone 6.* Every fixture above is a PDF:
/// `Document::open` parses it, and what the hash covers is the renderer. This
/// one is a ZIP of page images, and `Document::open` **builds** the document —
/// through [`tinker_pdf::DocumentBuilder`], out through the writer and back in
/// through `CosDocument::open` — so the hash covers the whole of that as well.
/// Nothing else in this file would move if the synthesiser started writing a
/// different document.
///
/// # What a move in this hash means
///
/// Wider than any other entry here, and worth reading before treating a
/// failure as a rendering change. This one moves if **any** of these changes
/// its answer:
///
/// - the ZIP reader — which entries exist, in what order, and what bytes they
///   hold (`tinker-pdf-zip`);
/// - the natural sort, because the first page is deliberately **not** first in
///   the archive and not first lexicographically either;
/// - the classification of an entry by its magic bytes, since a `.gif` here is
///   a placeholder page and a `.xml` is not a page at all;
/// - `png_scan`, `png_image`'s routing table, and the pass-through's
///   `/DecodeParms`;
/// - the PNG decoder and the `/SMask` split, for the one page that takes the
///   fallback route;
/// - `DocumentBuilder` — object numbering, dictionary key order, stream
///   framing — and `CosDocument`'s parse of what it wrote;
/// - the page geometry (one image pixel is one PDF point), and therefore the
///   bitmap's own dimensions, which are in the hash;
/// - and the renderer, as for every fixture above.
///
/// That breadth is the point rather than a defect: a fingerprint over a
/// synthesised document is the only thing in this repository that pins the
/// producer and the consumer to each other. But it means "the CBZ fingerprint
/// moved" is not by itself a rendering finding, and the failure has to be
/// attributed before the table is touched.
/// [`the_synthesised_document_is_the_same_bytes_on_every_target`] narrows it:
/// if that hash moved too, the synthesiser changed; if it did not, the renderer
/// did.
///
/// # The pages, and why each is here
///
/// Five entries, stored **back to front** so that the reading order is
/// something the fixture proves rather than something it inherits:
///
/// - `page2.png` is an **indexed** PNG at **four bits** a sample with a `tRNS`
///   naming a contiguous transparent run, so it passes through as
///   `/FlateDecode` with `/Predictor 15`, an `/Indexed` colour space whose
///   `/hival` is derived from the palette, and 8.9.6.4's colour-key `/Mask`.
///   It is page **0**, so it is the page the fingerprint above renders. A
///   sub-byte depth is deliberate: nothing else in this file packs samples
///   narrower than a byte except the JBIG2 stencil, and the `/Mask` compares
///   raw four-bit indices;
/// - `page3.png` is **RGBA**, which cannot pass through, so it takes the
///   decoder and is split into samples and an `/SMask`;
/// - `page4.gif` is a GIF, which this build refuses **by name at the page
///   level**: it becomes a placeholder page of the book's own size, keeping its
///   page number, which is gap 29's first "where a half-implementation is worse
///   than none";
/// - `page10.jpg` is a baseline JPEG, placed verbatim. No other fixture in this
///   file embeds one at all;
/// - `ComicInfo.xml` is metadata: not a page and not a warning, and **since
///   tier 4's W-ARCHIVE milestone 1 it is read**. Its `<Title>None</Title>`
///   reaches the synthesised document's `/Info`, which is why the document
///   hash below moved in that commit and the render fingerprint above did
///   not — the attribution this test's own doc comment asks for, made in the
///   direction it describes.
///
/// The names are **unpadded** on purpose. `page001` and `page010` sort
/// identically under lexicographic and natural order, so a padded fixture
/// proves nothing about ordering at all — gap 16's zero-padded-filename lesson,
/// which gap 29's design section restates for this format. Here the archive's
/// stored order, its lexicographic order and its natural order all disagree
/// about which entry is page 0: directory order and lexicographic order both
/// put `page10.jpg` first (16 x 16, a JPEG), and only the natural order this
/// build implements puts `page2.png` there (40 x 40, indexed). So a regression
/// to either wrong order changes the picture *and* the bitmap's dimensions.
#[cfg(feature = "comics")]
fn cbz_page() -> Vec<u8> {
    zip_archive(&[
        ("page10.jpg", grey_jpeg(16, 16)),
        // Six bytes of signature and a screen descriptor: enough to be
        // recognised as a GIF, which is all this entry is for.
        ("page4.gif", b"GIF89a\x08\x00\x08\x00\x00\x00\x00".to_vec()),
        ("page3.png", rgba_png(24, 24)),
        ("page2.png", indexed_png(40, 40)),
        (
            "ComicInfo.xml",
            b"<ComicInfo><Title>None</Title></ComicInfo>".to_vec(),
        ),
    ])
}

/// A ZIP of stored entries, from APPNOTE 6.3.10's field layouts.
///
/// Stored rather than deflated, and it matters for what this fixture is: a
/// deflated entry would put `deflate`'s output in the archive, so a change to
/// the *encoder* would change the fixture's own bytes. Everything here is
/// either a literal or a checksum.
fn zip_archive(files: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();

    for (name, data) in files {
        let offset = out.len() as u32;
        let crc = tinker_pdf_filters::crc32(data);
        let name = name.as_bytes();

        out.extend_from_slice(b"PK\x03\x04");
        out.extend_from_slice(&20u16.to_le_bytes()); // version needed
        out.extend_from_slice(&(1u16 << 11).to_le_bytes()); // bit 11: UTF-8
        out.extend_from_slice(&0u16.to_le_bytes()); // method 0: stored
        out.extend_from_slice(&0u32.to_le_bytes()); // time and date
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // extra field length
        out.extend_from_slice(name);
        out.extend_from_slice(data);

        central.extend_from_slice(b"PK\x01\x02");
        central.extend_from_slice(&20u16.to_le_bytes()); // version made by
        central.extend_from_slice(&20u16.to_le_bytes()); // version needed
        central.extend_from_slice(&(1u16 << 11).to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes()); // method
        central.extend_from_slice(&0u32.to_le_bytes()); // time and date
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&(data.len() as u32).to_le_bytes());
        central.extend_from_slice(&(data.len() as u32).to_le_bytes());
        central.extend_from_slice(&(name.len() as u16).to_le_bytes());
        central.extend_from_slice(&0u32.to_le_bytes()); // extra, comment
        central.extend_from_slice(&0u16.to_le_bytes()); // disk
        central.extend_from_slice(&0u16.to_le_bytes()); // internal attributes
        central.extend_from_slice(&0u32.to_le_bytes()); // external attributes
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name);
    }

    let directory_at = out.len() as u32;
    let count = files.len() as u16;
    out.extend_from_slice(&central);
    out.extend_from_slice(b"PK\x05\x06");
    out.extend_from_slice(&0u32.to_le_bytes()); // this disk, directory disk
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&(central.len() as u32).to_le_bytes());
    out.extend_from_slice(&directory_at.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // comment length
    out
}

/// 15948 5.3: length, type, data, and a CRC over the type and the data.
fn png_chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut covered = kind.to_vec();
    covered.extend_from_slice(data);
    out.extend_from_slice(&tinker_pdf_filters::crc32(&covered).to_be_bytes());
    out
}

/// A zlib stream (RFC 1950) whose deflate blocks are all **stored**.
///
/// Written out rather than produced by `zlib_compress` for the same reason the
/// archive above stores its entries: the pass-through copies these bytes into
/// the PDF verbatim, so a compressed IDAT would put the *encoder's* output into
/// a fingerprint that is supposed to be about the decoder, the embedder and the
/// writer. `0x7801` passes the modulo-31 check with FDICT clear and FLEVEL 0.
fn zlib_stored(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x78, 0x01];
    let mut chunks = data.chunks(0xFFFF).peekable();
    // An empty input still needs one block, or there is no final block at all.
    if data.is_empty() {
        out.extend_from_slice(&[1, 0, 0, 0xFF, 0xFF]);
    }
    while let Some(chunk) = chunks.next() {
        out.push(u8::from(chunks.peek().is_none())); // BFINAL, BTYPE 00
        out.extend_from_slice(&(chunk.len() as u16).to_le_bytes());
        out.extend_from_slice(&(!(chunk.len() as u16)).to_le_bytes());
        out.extend_from_slice(chunk);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for byte in data {
        a = (a + u32::from(*byte)) % 65521;
        b = (b + a) % 65521;
    }
    out.extend_from_slice(&((b << 16) | a).to_be_bytes());
    out
}

/// 15948 9.2's five row filters, applied over `stride` bytes a row with the
/// left-neighbour offset the format gives a sample of this width.
///
/// The tag cycles rather than being zero on every row, because `/Predictor 15`
/// exists precisely so that the filter may change from row to row, and a raster
/// filtered entirely with type 0 exercises none of it.
fn png_filter(rows: &[Vec<u8>], bpp: usize) -> Vec<u8> {
    let mut out = Vec::new();
    let mut previous = vec![0u8; rows.first().map_or(0, Vec::len)];
    for (y, row) in rows.iter().enumerate() {
        let tag = (y % 5) as u8;
        out.push(tag);
        for i in 0..row.len() {
            let a = if i >= bpp { i32::from(row[i - bpp]) } else { 0 };
            let b = i32::from(previous[i]);
            let c = if i >= bpp {
                i32::from(previous[i - bpp])
            } else {
                0
            };
            let predictor = match tag {
                1 => a,
                2 => b,
                3 => (a + b) / 2,
                4 => {
                    // 9.4's Paeth predictor, written out so this encoder is
                    // the specification's rather than the engine's.
                    let p = a + b - c;
                    let (pa, pb, pc) = ((p - a).abs(), (p - b).abs(), (p - c).abs());
                    if pa <= pb && pa <= pc {
                        a
                    } else if pb <= pc {
                        b
                    } else {
                        c
                    }
                }
                _ => 0,
            };
            out.push((i32::from(row[i]) - predictor) as u8);
        }
        previous.clone_from(row);
    }
    out
}

/// A four-bit indexed PNG with a `tRNS` naming a transparent run.
///
/// Sixteen palette entries, none of them white, so every opaque pixel counts as
/// ink; indices 0 and 1 are fully transparent, which is the shape 8.9.6.4's
/// `/Mask` expresses as the single inclusive range `[0 1]`. Two samples share
/// each byte, so the predictor's left-neighbour offset is one byte rather than
/// one sample — `ceil(1 x 4 / 8)`, floored at one.
fn indexed_png(width: u32, height: u32) -> Vec<u8> {
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[4, 3, 0, 0, 0]); // depth 4, colour type 3

    let mut palette = Vec::with_capacity(48);
    for i in 0..16u32 {
        palette.push((i * 16 + 8) as u8);
        palette.push((240 - i * 15) as u8);
        palette.push(((i * 37 + 11) % 251) as u8);
    }

    let stride = (width as usize).div_ceil(2);
    let mut rows = Vec::with_capacity(height as usize);
    for y in 0..height {
        let mut row = vec![0u8; stride];
        for x in 0..width {
            // Neither periodic in x nor in y, so a row or column dropped is
            // visible rather than absorbed by the pattern repeating.
            let index = ((x * 3 + y * 5 + (x * y) / 7) % 16) as u8;
            let at = (x / 2) as usize;
            if x % 2 == 0 {
                row[at] |= index << 4;
            } else {
                row[at] |= index;
            }
        }
        rows.push(row);
    }

    let mut out = Vec::from(PNG_SIGNATURE);
    out.extend_from_slice(&png_chunk(b"IHDR", &ihdr));
    out.extend_from_slice(&png_chunk(b"PLTE", &palette));
    // Indices 0 and 1 transparent, and every index past the array opaque.
    out.extend_from_slice(&png_chunk(b"tRNS", &[0x00, 0x00]));
    out.extend_from_slice(&png_chunk(b"IDAT", &zlib_stored(&png_filter(&rows, 1))));
    out.extend_from_slice(&png_chunk(b"IEND", b""));
    out
}

/// An eight-bit RGBA PNG, which is the routing table's "cannot pass through".
///
/// The alpha is a function of both axes so the `/SMask` the embedder splits out
/// is a picture rather than a constant, and no pixel is fully transparent, so
/// the whole raster is ink.
fn rgba_png(width: u32, height: u32) -> Vec<u8> {
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]); // depth 8, colour type 6

    let mut rows = Vec::with_capacity(height as usize);
    for y in 0..height {
        let mut row = Vec::with_capacity(width as usize * 4);
        for x in 0..width {
            row.push((x * 9 + 3) as u8);
            row.push((y * 9 + 5) as u8);
            row.push(((x * x + y * 3) % 256) as u8);
            row.push((64 + (x * 5 + y * 7) % 192) as u8);
        }
        rows.push(row);
    }

    let mut out = Vec::from(PNG_SIGNATURE);
    out.extend_from_slice(&png_chunk(b"IHDR", &ihdr));
    out.extend_from_slice(&png_chunk(b"IDAT", &zlib_stored(&png_filter(&rows, 4))));
    out.extend_from_slice(&png_chunk(b"IEND", b""));
    out
}

/// 15948 5.2's eight-byte signature.
const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

/// A baseline JPEG (ITU-T T.81), DC only, one grey component.
///
/// `width` and `height` must be multiples of eight. Two DC codes are defined so
/// that a multi-block image can say "no change" after the first, which is what
/// makes this a fixture rather than an 8 x 8 special case. It reaches the page
/// as `ImageData::Jpeg` — the bytes the archive holds, never re-encoded.
fn grey_jpeg(width: u16, height: u16) -> Vec<u8> {
    let mut out = vec![0xFF, 0xD8];

    // DQT, table 0, with a large DC quantiser so the one coded coefficient is
    // a value nobody could mistake for a blank page.
    let mut quant = [1u8; 64];
    quant[0] = 255;
    out.extend_from_slice(&[0xFF, 0xDB, 0x00, 0x43, 0x00]);
    out.extend_from_slice(&quant);

    // SOF0: baseline, 8-bit, one component, no subsampling, table 0.
    out.extend_from_slice(&[0xFF, 0xC0, 0x00, 0x0B, 0x08]);
    out.extend_from_slice(&height.to_be_bytes());
    out.extend_from_slice(&width.to_be_bytes());
    out.extend_from_slice(&[0x01, 0x01, 0x11, 0x00]);

    // DHT DC table 0: two two-bit codes, `00` for size 0 and `01` for size 2.
    let mut dc = vec![0x00, 0, 2];
    dc.extend_from_slice(&[0u8; 14]);
    dc.extend_from_slice(&[0x00, 0x02]);
    out.extend_from_slice(&[0xFF, 0xC4]);
    out.extend_from_slice(&((dc.len() + 2) as u16).to_be_bytes());
    out.extend_from_slice(&dc);

    // DHT AC table 0: one one-bit code, end-of-block.
    let mut ac = vec![0x10, 1];
    ac.extend_from_slice(&[0u8; 15]);
    ac.push(0x00);
    out.extend_from_slice(&[0xFF, 0xC4]);
    out.extend_from_slice(&((ac.len() + 2) as u16).to_be_bytes());
    out.extend_from_slice(&ac);

    // SOS: one component, the whole spectral band, no successive
    // approximation, which is what makes it sequential rather than progressive.
    out.extend_from_slice(&[0xFF, 0xDA, 0x00, 0x08, 0x01, 0x01, 0x00, 0x00, 0x3F, 0x00]);

    let blocks = usize::from(width).div_ceil(8) * usize::from(height).div_ceil(8);
    let mut coded: Vec<u8> = Vec::new();
    for block in 0..blocks {
        // Size 2 then `00`, which F.1.2.1's table reads as -3: a DC of -765
        // after dequantisation, which the level shift puts near 32. Every
        // block after the first codes size 0, which is "no change".
        coded.extend_from_slice(if block == 0 { &[0, 1, 0, 0] } else { &[0, 0] });
        coded.push(0); // the AC end-of-block
    }
    while coded.len() % 8 != 0 {
        coded.push(1);
    }
    for byte in coded.chunks(8) {
        let packed = byte.iter().fold(0u8, |acc, bit| (acc << 1) | bit);
        out.push(packed);
        // B.1.1.5: a 0xFF inside the entropy-coded segment is byte-stuffed.
        if packed == 0xFF {
            out.push(0x00);
        }
    }

    out.extend_from_slice(&[0xFF, 0xD9]);
    out
}

/// An `/MMType1` font embedding `type1_support`'s two-axis, four-master
/// Type 1 program, named `TestMM_500_700_`: the instance at weight 500 and
/// width 700, which the facade reads from the name and the font crate blends
/// (`docs/design/type42-and-multiple-master.md`). Its two glyphs are one at
/// 40 points and one at 24 on a half point, so their edges land on two
/// sub-pixel phases; `multiple_master.rs` holds the page to a plain Type 1
/// twin drawn from the instance's outlines.
fn multiple_master_page() -> Vec<u8> {
    type1_support::content_page(
        "MMType1",
        "TestMM_500_700_",
        &type1_support::multiple_master_program(),
    )
}

/// Three fonts embedding Type 42 programs around [`curvy_font`] (FT-10.3,
/// `type42_support::type42_page`): a `/TrueType` font's in hexadecimal
/// strings under `/FontFile2`, read through the face's `cmap`; a `/Type1`
/// font's in binary strings under `/FontFile`, read by name through
/// `/CharStrings`; and a composite font's under `/FontFile3`, read by CID.
/// `type42_fonts.rs` holds the page to its twin embedding the face itself.
fn type42_page() -> Vec<u8> {
    type42_support::type42_page(&curvy_font())
}

/// **A page drawn through a metric-matched substitute** (FT-14.6,
/// `docs/design/metric-substitution.md`): `matching_support::matched_page`,
/// `lHo` and `oHl` in an unembedded TrueType font whose `/Widths`,
/// `/ItalicAngle`, heights and `/StemV` each differ from the face that draws
/// it, opened as [`Open::Matched`] with the switch on. Each glyph is
/// emboldened to the stem asked, scaled to the x-height or the cap height,
/// fitted to its width and sheared by `tinker_pdf_math`'s tangent of the
/// angle, so every transform's arithmetic is in the hash.
fn metric_matched_page() -> Vec<u8> {
    matching_support::matched_page()
}

fn page_with(content: &str, width: f64, height: f64) -> Vec<u8> {
    format!(
        "%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {width} {height}]\n\
   /Contents 4 0 R >>\nendobj\n\
4 0 obj\n<< /Length {} >>\nstream\n{content}\nendstream\nendobj\n\
trailer\n<< /Size 5 /Root 1 0 R >>\n%%EOF\n",
        content.len()
    )
    .into_bytes()
}

/// **The fourteenth fingerprint's page, and the first in this file whose input
/// this repository did not author.**
///
/// Every other fixture here is bytes assembled a few lines above it, from a
/// specification this repository read. That is the whole of gap 29's closing
/// limitation — *"the first real archive this meets may find something, and
/// nothing here would have"* — arriving in the one file where it matters most,
/// because a fingerprint over a document we wrote pins this engine to its own
/// reading of a format rather than to the format.
///
/// This one is `wpf-image-and-text.xps` from
/// [milestone 1's corpus](xps/README.md): every byte of it was written by
/// `System.Windows.Xps.Packaging.XpsDocument`, WPF's `ReachFramework`
/// serialiser, on Windows 11. `include_bytes!` rather than `std::fs`, because
/// this file runs on `wasm32-wasip1` under wasmtime with no preopened
/// directory and a fixture that cannot be read is a fixture that cannot be
/// hashed.
///
/// # Why this package and not one of the other seven
///
/// All eight render with nothing owed after milestone 8, so any of them would
/// produce a stable hash. This is the only one that puts **every** layer gap 30
/// built on one page:
///
/// - OPC — `[Content_Types].xml` with an `Override`, `/_rels/.rels`, a part's
///   derived `_rels` name, and a relative target resolved against its source
///   part;
/// - the spine — `FixedDocumentSequence` to `FixedDocument` to `FixedPage`,
///   through relationships and media types rather than extensions;
/// - `FixedPage.Resources`, a `ResourceDictionary` and a `{StaticResource}`,
///   which is 14.2.5's scoping and the reason milestone 6's row exists;
/// - an `ImageBrush` over a PNG part, **passed through** rather than decoded,
///   with 13.4.1's resolution deciding the viewbox's units, painted as a PDF
///   tiling pattern with the four-times cell flips do not need here;
/// - a `Glyphs` run with `Indices=",53"` — the empty-glyph-index form nothing
///   in ECMA-388 predicts — through 9.1.7.3's ODTTF de-obfuscation and out to
///   milestone 5's Type0/CIDFontType2 font with `/Identity-H`.
///
/// So a change anywhere from the ZIP reader to the glyph rasteriser moves it,
/// which is the same breadth `cbz_page` carries and more of it: the CBZ
/// fixture reaches no XML, no font and no pattern at all.
///
/// # What a move in this hash means
///
/// The same attribution problem `cbz_page`'s doc comment sets out, one format
/// wider. This moves if the ZIP reader, the XML parser, the OPC layer, the
/// spine, the markup walk, the brush grammar, the geometry parser, the ODTTF
/// key arithmetic, `DocumentBuilder`, `CosDocument`'s parse of what it wrote,
/// or the renderer changes its answer.
/// [`the_synthesised_fixed_document_is_the_same_bytes_on_every_target`] is what
/// narrows it: if that hash moved too, the synthesiser changed; if it did not,
/// the renderer did.
#[cfg(feature = "xps")]
fn xps_package() -> Vec<u8> {
    include_bytes!("xps/wpf-image-and-text.xps").to_vec()
}

/// **The fifteenth fingerprint's book, and the first page here whose page
/// number is a caller's decision.**
///
/// `pandoc-book-cover.epub` from [milestone 1's corpus](epub/README.md): pandoc
/// 3.10.2 wrote every byte of it on 19 August 2026, from `source/book.md` in
/// that directory. It is the second real producer's file in this file — gap 30's
/// XPS was the first — and `include_bytes!` rather than `std::fs` for the same
/// reason, because this test runs on `wasm32-wasip1` under wasmtime with no
/// preopened directory.
///
/// # Why this book and not one of the other five
///
/// All six read with nothing owed, so any of them would hash stably. This is
/// the only one that puts the whole of gap 31 on one spine:
///
/// - OCF — `META-INF/container.xml`, a `full-path` resolved from the container
///   root, and pandoc's seventh `META-INF` entry that §4.2.6.3 does not reserve;
/// - the package document — EPUB 3.0, a manifest of eight, a spine of five, and
///   **both** a navigation document and an NCX, which milestone 1 found only
///   this producer writes;
/// - the doctype — `<!DOCTYPE html>` on every content document, which the
///   parser refused outright until milestone 2 gave it a mode;
/// - the cascade — 276 qualified rules and 582 declarations out of pandoc's own
///   stylesheet, over the user-agent sheet milestone 8 wrote;
/// - layout — 386 boxes, 4 103 charged break opportunities, UAX #14's line
///   breaking over an em dash, an ellipsis, a non-breaking hyphen and a
///   Japanese line, and pagination into **seven** pages from five itemrefs;
/// - the writer — eight `/Link` annotations and an outline, which is milestone
///   5's work and reaches no other fixture in this file.
///
/// So a change anywhere from the ZIP reader to the line breaker moves it, which
/// is a wider blast radius than `cbz_page`'s or `xps_package`'s: neither of
/// those reaches a stylesheet, a box tree or a line break at all.
///
/// # What a move in this hash means
///
/// The same attribution problem the other two carry, one format wider again.
/// [`the_synthesised_book_is_the_same_bytes_on_every_target`] is what narrows
/// it: if that hash moved too, the reader or the writer changed; if it did not,
/// the renderer did. And
/// [`a_book_is_stable_at_each_page_box_and_the_two_boxes_differ`] is what says
/// the page this hash is over is the page the caller's box produced.
#[cfg(feature = "epub")]
fn epub_book() -> Vec<u8> {
    include_bytes!("epub/pandoc-book-cover.epub").to_vec()
}

/// The characters [`fallback_produced_page`] and [`fallback_read_page`]
/// draw, each with the faces the lookup asks for it in order: Armenian HO,
/// Georgian KHAR, Ethiopic GLOTTAL A, Cherokee TSA and N-ARY SUMMATION.
#[cfg(feature = "fallback-fonts")]
const FALLBACK_CHARACTERS: [(char, &[&str]); 5] = [
    ('\u{0540}', &["Noto Sans Armenian"]),
    ('\u{10E5}', &["Noto Sans Georgian"]),
    ('\u{12A0}', &["Noto Sans Ethiopic"]),
    ('\u{13E3}', &["Noto Sans Cherokee"]),
    ('\u{2211}', &["Noto Sans", "Noto Sans Math"]),
];

/// **A page set in several fallback faces through the producing path**
/// (FT-02.7; `docs/design/fallback-faces.md`, "The two paths"): an HTML
/// document laid out by `DocumentBuilder::from_html` with a word each of
/// Armenian, Georgian, Ethiopic and Cherokee and a line of mathematics,
/// each drawn in the face the fallback lookup gives it and embedded as a
/// composite font. It asserts the document embeds at least two of the
/// fallback faces, so the hash is about them.
#[cfg(all(feature = "fallback-fonts", feature = "html"))]
fn fallback_produced_page() -> Vec<u8> {
    use tinker_pdf::{DocumentBuilder, FromHtml, PageBox};
    let html = concat!(
        r#"<?xml version="1.0" encoding="utf-8"?>"#,
        r#"<html xmlns="http://www.w3.org/1999/xhtml"><head><title>t</title></head><body>"#,
        "<p>\u{0540}\u{0561}\u{0575}\u{0565}\u{0580}\u{0565}\u{0576}</p>",
        "<p>\u{10E5}\u{10D0}\u{10E0}\u{10D7}\u{10E3}\u{10DA}\u{10D8}</p>",
        "<p>\u{12A0}\u{121B}\u{122D}\u{129B}</p>",
        "<p>\u{13E3}\u{13B3}\u{13A9}</p>",
        "<p>\u{2211} \u{222B} \u{221A} \u{2202}</p>",
        "</body></html>"
    );
    let (builder, _) = DocumentBuilder::from_html(html, "", PageBox::new(200.0, 200.0))
        .expect("the markup lays out");
    let bytes = builder.finish();
    let doc = written_support::authored("fallback produced page", &bytes);
    let faces: std::collections::BTreeSet<String> = doc
        .fonts()
        .into_iter()
        .map(|font| font.name)
        .filter(|name| name.starts_with("NotoSans"))
        .collect();
    assert!(
        faces.len() >= 2,
        "the page draws from fewer than two fallback faces: {faces:?}"
    );
    bytes
}

/// **A page drawn through the reading path in several fallback faces**
/// (FT-02.7; `docs/design/fallback-faces.md`, "The two paths"): an
/// unembedded simple TrueType font whose `/Differences` names
/// [`FALLBACK_CHARACTERS`] by their `uni` names, which no provider draws,
/// each glyph shown alone forty points from the last. With `bundled-fonts`
/// the font's Liberation substitute draws what it has, the summation, and the
/// lookup the four it lacks. Before it hands the page on it renders it once
/// and holds each glyph's ink to the box its face's outline fills there, so
/// the page draws from the fallback faces and the hash is about them.
#[cfg(feature = "fallback-fonts")]
fn fallback_read_page() -> Vec<u8> {
    let names: String = FALLBACK_CHARACTERS
        .iter()
        .map(|(c, _)| format!(" /uni{:04X}", u32::from(*c)))
        .collect();
    let content = "BT /F0 24 Tf 20 40 Td (A) Tj 40 0 Td (B) Tj 40 0 Td (C) Tj 40 0 Td (D) Tj \
                   40 0 Td (E) Tj ET";
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 240 80] \
         /Resources << /Font << /F0 5 0 R >> >> /Contents 4 0 R >>"
            .to_string(),
        format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        ),
        format!(
            "<< /Type /Font /Subtype /TrueType /BaseFont /Unembedded \
             /Encoding << /Differences [65{names}] >> /FirstChar 65 /LastChar 69 \
             /Widths [600 600 600 600 600] /FontDescriptor 6 0 R >>"
        ),
        "<< /Type /FontDescriptor /FontName /Unembedded /Flags 32 \
         /FontBBox [0 -200 1000 800] /ItalicAngle 0 /Ascent 800 /Descent -200 \
         /CapHeight 700 /StemV 80 >>"
            .to_string(),
    ];
    let mut out = String::from("%PDF-1.7\n");
    let mut offsets = Vec::new();
    for (at, object) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.push_str(&format!("{} 0 obj\n{object}\nendobj\n", at + 1));
    }
    let xref = out.len();
    out.push_str(&format!(
        "xref\n0 {}\n0000000000 65535 f \n",
        objects.len() + 1
    ));
    for offset in &offsets {
        out.push_str(&format!("{offset:010} 00000 n \n"));
    }
    out.push_str(&format!(
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
        objects.len() + 1
    ));
    let bytes = out.into_bytes();
    static HELD: std::sync::OnceLock<()> = std::sync::OnceLock::new();
    HELD.get_or_init(|| held_to_its_faces(&bytes));
    bytes
}

/// Holds [`fallback_read_page`]'s glyphs to their faces: rendered at 1x and
/// reporting nothing, each glyph's ink lies inside the box its face's
/// outline fills at its place, a pixel either way, and fills most of it.
#[cfg(feature = "fallback-fonts")]
fn held_to_its_faces(bytes: &[u8]) {
    use tinker_pdf_font::{glyf, Segment, Sfnt};
    let bitmap = Document::open(bytes.to_vec())
        .expect("it opens")
        .page(0)
        .expect("a page")
        .render(&RenderOptions::default());
    assert!(bitmap.warnings.is_empty(), "{:?}", bitmap.warnings);
    let height = f64::from(bitmap.height);
    let mut faces = std::collections::BTreeSet::new();
    for (at, (c, families)) in FALLBACK_CHARACTERS.iter().enumerate() {
        let origin = (20.0 + 40.0 * at as f64, 40.0);
        let (family, program) = substitute_for(*c)
            .or_else(|| {
                families.iter().find_map(|family| {
                    let program = tinker_pdf_font::bundled::fallback_face(family)?;
                    let sfnt = Sfnt::parse(&program)?;
                    sfnt.glyph_for_char(*c)
                        .filter(|glyph| *glyph != 0)
                        .map(|_| (*family, program.clone()))
                })
            })
            .unwrap_or_else(|| panic!("no face of {families:?} maps {c:?}"));
        let sfnt = Sfnt::parse(&program).expect("the face reads");
        let glyph = sfnt.glyph_for_char(*c).expect("the face maps it");
        let outline = glyf::outline(&sfnt, glyph).expect("the glyph reads");
        let units = f64::from(sfnt.units_per_em);
        let mut want = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
        for segment in &outline.segments {
            let points: Vec<(f64, f64)> = match *segment {
                Segment::MoveTo { x, y } | Segment::LineTo { x, y } => vec![(x, y)],
                Segment::QuadTo { cx, cy, x, y } => vec![(cx, cy), (x, y)],
                Segment::CurveTo {
                    c1x,
                    c1y,
                    c2x,
                    c2y,
                    x,
                    y,
                } => vec![(c1x, c1y), (c2x, c2y), (x, y)],
                Segment::Close => vec![],
            };
            for (x, y) in points {
                let (x, y) = (
                    origin.0 + x * 24.0 / units,
                    height - (origin.1 + y * 24.0 / units),
                );
                want = [
                    want[0].min(x),
                    want[1].min(y),
                    want[2].max(x),
                    want[3].max(y),
                ];
            }
        }
        let mut drawn: Option<[usize; 4]> = None;
        let (from, to) = (origin.0 as usize, (origin.0 + 40.0) as usize);
        for y in 0..bitmap.height as usize {
            for x in from..to.min(bitmap.width as usize) {
                let pixel = y * bitmap.stride + x * bitmap.components();
                if bitmap.data.get(pixel).is_some_and(|value| *value < 128) {
                    drawn = Some(match drawn {
                        None => [x, y, x, y],
                        Some([x0, y0, x1, y1]) => [x0.min(x), y0.min(y), x1.max(x), y1.max(y)],
                    });
                }
            }
        }
        let drawn = drawn.unwrap_or_else(|| panic!("{c:?} inks nothing"));
        let inside = drawn[0] as f64 >= want[0] - 1.0
            && drawn[1] as f64 >= want[1] - 1.0
            && drawn[2] as f64 <= want[2] + 1.0
            && drawn[3] as f64 <= want[3] + 1.0;
        let filling = (drawn[2] - drawn[0] + 1) as f64 >= 0.7 * (want[2] - want[0])
            && (drawn[3] - drawn[1] + 1) as f64 >= 0.7 * (want[3] - want[1]);
        assert!(
            inside && filling,
            "{c:?} is not drawn as {family} draws it: inks {drawn:?}, the face {want:?}"
        );
        faces.insert(family);
    }
    assert!(faces.len() >= 2, "drawn from {faces:?}");
}

/// The face that draws `c` before the lookup is asked in
/// [`fallback_read_page`]'s font: with `bundled-fonts` its Liberation
/// substitute, the sans-serif face the bundled set gives an unknown name with
/// no serif flag, where it maps `c`; none without them.
#[cfg(feature = "fallback-fonts")]
fn substitute_for(c: char) -> Option<(&'static str, std::sync::Arc<Vec<u8>>)> {
    #[cfg(feature = "bundled-fonts")]
    {
        use tinker_pdf_font::bundled::{face, Family};
        let program = face(Family::Sans, false, false);
        tinker_pdf_font::Sfnt::parse(program)?
            .glyph_for_char(c)
            .filter(|glyph| *glyph != 0)
            .map(|_| ("Liberation Sans", std::sync::Arc::new(program.to_vec())))
    }
    #[cfg(not(feature = "bundled-fonts"))]
    {
        let _ = c;
        None
    }
}

/// The long words of [`hyphenated_text`]: British English of twelve letters
/// and more, each ASCII and none holding a hyphen, so a line whose last word
/// does not fit has letters enough to break inside it.
#[cfg(all(feature = "epub", feature = "hyphenation"))]
const LONG_WORDS: [&str; 16] = [
    "accommodation",
    "administration",
    "characteristic",
    "communication",
    "consideration",
    "environmental",
    "establishment",
    "extraordinary",
    "independently",
    "international",
    "investigation",
    "neighbourhood",
    "organisation",
    "particularly",
    "responsibility",
    "understanding",
];

/// The short words [`hyphenated_text`] sets between the long ones.
#[cfg(all(feature = "epub", feature = "hyphenation"))]
const SHORT_WORDS: [&str; 8] = ["the", "of", "and", "in", "with", "for", "an", "by"];

/// The text of [`hyphenated_book`]'s one paragraph: sixty pairs of a long
/// word and a short one, in sentences of six pairs, the long words stepping
/// through [`LONG_WORDS`] by seven and the short through [`SHORT_WORDS`] by
/// three, so it is one text on every target. It holds no hyphen and no soft
/// hyphen, which [`hyphenated_book`] asserts: a line of its page that ends
/// in a hyphen ends at an automatic point.
#[cfg(all(feature = "epub", feature = "hyphenation"))]
fn hyphenated_text() -> String {
    let mut text = String::new();
    for i in 0..60 {
        let long = LONG_WORDS[(i * 7) % LONG_WORDS.len()];
        if i % 6 == 0 {
            if i > 0 {
                text.push_str(". ");
            }
            let mut letters = long.chars();
            if let Some(first) = letters.next() {
                text.extend(first.to_uppercase());
                text.push_str(letters.as_str());
            }
        } else {
            text.push(' ');
            text.push_str(long);
        }
        text.push(' ');
        text.push_str(SHORT_WORDS[(i * 3) % SHORT_WORDS.len()]);
    }
    text.push('.');
    text
}

/// **A page of a generated book set in `hyphens: auto`** (`css-text-3` §5.3,
/// FT-15.7): one chapter in British English, `xml:lang="en-GB"` on its root,
/// whose one paragraph, [`hyphenated_text`], its stylesheet sets in
/// `hyphens: auto`, so the vendored `en-GB` dictionary's points are break
/// opportunities and a line whose last word does not fit breaks inside it,
/// at a point, and draws a hyphen there.
///
/// A ZIP of stored entries, as [`cbz_page`]'s is, so the book's bytes are
/// literals and checksums and no encoder's output. It embeds no face, so its
/// lines break by the standard 14's metrics and its glyphs are drawn by
/// [`book_face`], as the `epub` fixture's are; opened at 288 x 360 points
/// (`Open::Hyphenated`), its paragraph runs onto a second page, so the page
/// hashed, the first, is full of lines.
#[cfg(all(feature = "epub", feature = "hyphenation"))]
fn hyphenated_book() -> Vec<u8> {
    let text = hyphenated_text();
    assert!(
        !text.contains('-') && !text.contains('\u{AD}'),
        "the book's text holds a hyphen of its own, so a line ending in one \
         would not say that the line broke at an automatic point"
    );
    let container = concat!(
        r#"<?xml version="1.0" encoding="UTF-8"?>"#,
        r#"<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">"#,
        r#"<rootfiles><rootfile full-path="EPUB/content.opf" "#,
        r#"media-type="application/oebps-package+xml"/></rootfiles></container>"#
    );
    let package = concat!(
        r#"<?xml version="1.0" encoding="utf-8"?>"#,
        r#"<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="pub-id">"#,
        r#"<metadata xmlns:dc="http://purl.org/dc/elements/1.1/">"#,
        r#"<dc:identifier id="pub-id">urn:uuid:1f0c2c1e-0000-4000-8000-0000000000d1</dc:identifier>"#,
        r#"<dc:title>A Hyphenated Book</dc:title><dc:language>en-GB</dc:language>"#,
        r#"</metadata><manifest>"#,
        r#"<item id="c1" href="chapter.xhtml" media-type="application/xhtml+xml"/>"#,
        r#"</manifest><spine><itemref idref="c1"/></spine></package>"#
    );
    let chapter = format!(
        concat!(
            r#"<?xml version="1.0" encoding="utf-8"?>"#,
            r#"<html xmlns="http://www.w3.org/1999/xhtml" xml:lang="en-GB"><head>"#,
            r#"<title>A Hyphenated Chapter</title><style>p {{ hyphens: auto }}</style>"#,
            r#"</head><body><p>{text}</p></body></html>"#
        ),
        text = text
    );
    zip_archive(&[
        ("mimetype", b"application/epub+zip".to_vec()),
        ("META-INF/container.xml", container.as_bytes().to_vec()),
        ("EPUB/content.opf", package.as_bytes().to_vec()),
        ("EPUB/chapter.xhtml", chapter.into_bytes()),
    ])
}

/// The page at `at` of an [`Open::Hyphenated`] fixture ends at least one of
/// its lines in a hyphen. Its book's text holds none, nor a soft hyphen, so
/// each line that does ends at an automatic point, drawn and read back as
/// U+002D (`docs/design/hyphenation.md`): the fixture's fingerprint is about
/// hyphenation, and a build whose dictionaries stopped breaking words fails
/// here before its page is hashed.
#[cfg(all(feature = "epub", feature = "hyphenation"))]
#[track_caller]
fn assert_a_line_ends_at_an_automatic_point(fixture: &Fixture, document: &Document, at: u32) {
    let text = document.page(at).expect("a page").text();
    let lines: Vec<String> = text
        .lines()
        .iter()
        .map(|line| line.text.trim_end().to_string())
        .collect();
    let automatic = lines.iter().filter(|line| line.ends_with('-')).count();
    assert!(
        automatic > 0,
        "the {} fixture's page {at} ends none of its {} lines at an automatic \
         point, so its fingerprint is not about hyphenation. Its lines: {lines:?}",
        fixture.name,
        lines.len(),
    );
}

/// Default colour spaces (8.6.5.6): a page whose device colours are drawn
/// through the defaults its `/ColorSpace` names.
///
/// *Added October 2026, with K-02.2.* No other fixture here names a default,
/// so a build that stopped substituting one would move nothing in this file.
/// This page names all three, each through different arithmetic:
/// `/DefaultGray` a CalGray, whose gamma is `tinker-pdf-math`'s `pow`;
/// `/DefaultRGB` a CalRGB, three gammas and a matrix; and `/DefaultCMYK` an
/// ICC printer profile, whose four-channel lookup table is integer
/// interpolation. It paints through them by the device operators, which ask
/// the resource seam only in a scope with a default, by a DeviceCMYK shading,
/// an `/Indexed` base and a sampled image, so the hash covers the operator
/// branch, the seam and the image decode at once.
fn default_spaces_page() -> Vec<u8> {
    let content = "q 0 0 120 30 re W n /Sh0 sh Q\n\
                   0.3 g 0 30 30 50 re f\n\
                   0.2 0.5 0.8 rg 30 30 30 50 re f\n\
                   0.1 0.6 0.3 0.2 k 60 30 30 50 re f\n\
                   /CS1 cs 1 sc 90 30 30 25 re f\n\
                   q 30 0 0 25 90 55 cm /Im0 Do Q";
    let samples = "3366991188DDCC4422FF8800>";
    let profile = default_cmyk_profile();
    let mut bytes = format!(
        "%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 120 80]\n\
   /Resources << /ColorSpace <<\n\
       /DefaultGray [/CalGray << /WhitePoint [0.9505 1 1.089] /Gamma 2.2 >>]\n\
       /DefaultRGB [/CalRGB << /WhitePoint [0.9505 1 1.089] /Gamma [1.8 1.8 1.8]\n\
         /Matrix [0.4124 0.2126 0.0193 0.3576 0.7152 0.1192 0.1805 0.0722 0.9505] >>]\n\
       /DefaultCMYK [/ICCBased 6 0 R]\n\
       /CS1 [/Indexed /DeviceRGB 1 <4080C0C08040>] >>\n\
     /Shading << /Sh0 << /ShadingType 2 /ColorSpace /DeviceCMYK /Coords [0 0 120 0]\n\
       /Function << /FunctionType 2 /Domain [0 1] /C0 [0.1 0.6 0.3 0.2]\n\
                    /C1 [0.5 0.1 0.2 0.3] /N 1 >> /Extend [true true] >> >>\n\
     /XObject << /Im0 5 0 R >> >>\n\
   /Contents 4 0 R >>\nendobj\n\
4 0 obj\n<< /Length {} >>\nstream\n{content}\nendstream\nendobj\n\
5 0 obj\n<< /Type /XObject /Subtype /Image /Width 4 /Height 1 /ColorSpace /DeviceRGB\n\
   /BitsPerComponent 8 /Filter /ASCIIHexDecode /Length {} >>\nstream\n{samples}\nendstream\nendobj\n\
6 0 obj\n<< /N 4 /Length {} >>\nstream\n",
        content.len(),
        samples.len(),
        profile.len()
    )
    .into_bytes();
    bytes.extend_from_slice(&profile);
    bytes.extend_from_slice(b"\nendstream\nendobj\ntrailer\n<< /Size 7 /Root 1 0 R >>\n%%EOF\n");
    bytes
}

/// The `/DefaultCMYK` of [`default_spaces_page`]: a version 2 printer
/// profile whose one `mft2` table takes four inks to XYZ on a grid of two
/// points an axis, each corner the light of its inks squeezed into a tenth
/// to nine tenths, so no colour comes out as 8.6.4.4 converts it.
fn default_cmyk_profile() -> Vec<u8> {
    let s15 = |value: f64| (((value * 65536.0).round() as i32) as u32).to_be_bytes();
    let mut tag = b"mft2\0\0\0\0".to_vec();
    tag.extend_from_slice(&[4, 3, 2, 0]);
    for row in 0..3 {
        for column in 0..3 {
            tag.extend_from_slice(&s15(if row == column { 1.0 } else { 0.0 }));
        }
    }
    tag.extend_from_slice(&2u16.to_be_bytes());
    tag.extend_from_slice(&2u16.to_be_bytes());
    for _ in 0..4 {
        tag.extend_from_slice(&0u16.to_be_bytes());
        tag.extend_from_slice(&u16::MAX.to_be_bytes());
    }
    // sRGB's primaries adapted to D50, the last ink (black) varying fastest.
    let primaries = [
        [0.436_065, 0.222_488, 0.013_916],
        [0.385_147, 0.716_873, 0.097_076],
        [0.143_066, 0.060_607, 0.714_096],
    ];
    for corner in 0..16u32 {
        let ink = |bit: u32| f64::from((corner >> bit) & 1);
        let (c, m, y, k) = (ink(3), ink(2), ink(1), ink(0));
        let light = [
            0.1 + 0.8 * (1.0 - c) * (1.0 - k),
            0.1 + 0.8 * (1.0 - m) * (1.0 - k),
            0.1 + 0.8 * (1.0 - y) * (1.0 - k) * 0.7,
        ];
        let xyz: [f64; 3] = std::array::from_fn(|axis| {
            primaries
                .iter()
                .zip(light)
                .map(|(primary, amount)| primary[axis] * amount)
                .sum()
        });
        for value in xyz {
            // 1.0 is 0x8000 in the connection space's sixteen-bit encoding.
            tag.extend_from_slice(&((value * 32768.0).round() as u16).to_be_bytes());
        }
    }
    for _ in 0..3 {
        tag.extend_from_slice(&0u16.to_be_bytes());
        tag.extend_from_slice(&u16::MAX.to_be_bytes());
    }
    let offset = 128 + 4 + 12;
    let size = (offset + tag.len()).div_ceil(4) * 4;
    let mut profile = vec![0u8; 128];
    profile[0..4].copy_from_slice(&(size as u32).to_be_bytes());
    profile[8..12].copy_from_slice(&0x0240_0000u32.to_be_bytes());
    profile[12..16].copy_from_slice(b"prtr");
    profile[16..20].copy_from_slice(b"CMYK");
    profile[20..24].copy_from_slice(b"XYZ ");
    profile[36..40].copy_from_slice(b"acsp");
    profile.extend_from_slice(&1u32.to_be_bytes());
    profile.extend_from_slice(b"A2B0");
    profile.extend_from_slice(&(offset as u32).to_be_bytes());
    profile.extend_from_slice(&(tag.len() as u32).to_be_bytes());
    profile.extend_from_slice(&tag);
    profile.resize(size, 0);
    profile
}

/// ICC conversion (8.6.5.5): every model of profile the engine reads, on one
/// page, beside a device image as its control.
///
/// *Added with P-22.3*, so that reading a lookup-table transform through an
/// integer grid (P-22.4) moves a fingerprint where it moves pixels. Five
/// pieces, each covering its part of a 120 x 80 page whole:
///
/// - **an 8-bit CMYK image through a four-channel `mft2` profile over a Lab
///   connection space** ([`icc_cmyk_lab_profile`]), the one conversion here a
///   grid stands in for;
/// - **the same samples as `/DeviceCMYK`**, 8.6.4.4's arithmetic and no
///   profile: the control beside it;
/// - **an RGB image and a fill through one matrix/TRC profile**
///   ([`icc_rgb_profile`]), the profile object the two share, so a fill and an
///   image pixel go through one compiled transform;
/// - **a grey-profile image** ([`icc_grey_profile`]), one curve.
///
/// Each picture's samples are drawn ten by ten pixels at whole-pixel offsets,
/// magnified without `/Interpolate`, so every pixel is one sample's converted
/// colour and a move in the hash is a move in a conversion. No sample is
/// unprinted paper or white, so every pixel of the page is ink.
fn icc_page() -> Vec<u8> {
    let content = "q 60 0 0 40 0 40 cm /Im0 Do Q\n\
                   q 60 0 0 40 60 40 cm /Im1 Do Q\n\
                   q 40 0 0 40 0 0 cm /Im2 Do Q\n\
                   q 40 0 0 40 40 0 cm /Im3 Do Q\n\
                   /CS1 cs 0.2 0.55 0.8 scn 80 0 40 40 re f";
    // Six by four inks, each channel stepped through the byte range at its
    // own rate, so the picture holds light and rich colours, near-black and
    // nearly no ink; the black ink is full in one sample and absent in four.
    let ink: Vec<u8> = (0..24u32)
        .flat_map(|i| {
            [
                (i * 37 + 11) % 256,
                (i * 91 + 40) % 256,
                (i * 53 + 200) % 256,
                (i * 23) % 256,
            ]
        })
        .map(|v| v as u8)
        .collect();
    let rgb: Vec<u8> = (0..16u32)
        .flat_map(|i| [(i * 61) % 256, (i * 29 + 90) % 256, (i * 113 + 30) % 256])
        .map(|v| v as u8)
        .collect();
    let grey: Vec<u8> = (0..16u32).map(|i| (i * 15 + 5) as u8).collect();
    let (ink, rgb, grey) = (hex(&ink), hex(&rgb), hex(&grey));
    let image = |width: u32, height: u32, space: &str, samples: &str| {
        format!(
            "<< /Type /XObject /Subtype /Image /Width {width} /Height {height}\n\
   /ColorSpace {space} /BitsPerComponent 8 /Filter /ASCIIHexDecode\n\
   /Length {} >>\nstream\n{samples}\nendstream",
            samples.len()
        )
    };
    let mut bytes = format!(
        "%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 120 80]\n\
   /Resources << /ColorSpace << /CS1 [/ICCBased 8 0 R] >>\n\
     /XObject << /Im0 5 0 R /Im1 6 0 R /Im2 10 0 R /Im3 11 0 R >> >>\n\
   /Contents 4 0 R >>\nendobj\n\
4 0 obj\n<< /Length {} >>\nstream\n{content}\nendstream\nendobj\n\
5 0 obj\n{}\nendobj\n\
6 0 obj\n{}\nendobj\n",
        content.len(),
        image(6, 4, "[/ICCBased 7 0 R]", &ink),
        image(6, 4, "/DeviceCMYK", &ink),
    )
    .into_bytes();
    for (number, components, profile) in [
        (7, 4, icc_cmyk_lab_profile()),
        (8, 3, icc_rgb_profile()),
        (9, 1, icc_grey_profile()),
    ] {
        bytes.extend_from_slice(
            format!(
                "{number} 0 obj\n<< /N {components} /Length {} >>\nstream\n",
                profile.len()
            )
            .as_bytes(),
        );
        bytes.extend_from_slice(&profile);
        bytes.extend_from_slice(b"\nendstream\nendobj\n");
    }
    bytes.extend_from_slice(
        format!(
            "10 0 obj\n{}\nendobj\n\
11 0 obj\n{}\nendobj\n\
trailer\n<< /Size 12 /Root 1 0 R >>\n%%EOF\n",
            image(4, 4, "[/ICCBased 8 0 R]", &rgb),
            image(4, 4, "[/ICCBased 9 0 R]", &grey),
        )
        .as_bytes(),
    );
    bytes
}

/// A version 2 ICC profile of `class`, data space `space` and connection space
/// `pcs`, carrying `tags` in the order given: the header and tag table ICC.1
/// 7.2 and 7.3 lay out, each tag's data padded to four bytes.
fn icc_profile_bytes(
    class: &[u8; 4],
    space: &[u8; 4],
    pcs: &[u8; 4],
    tags: &[([u8; 4], Vec<u8>)],
) -> Vec<u8> {
    let mut profile = vec![0u8; 128];
    profile[8..12].copy_from_slice(&0x0210_0000u32.to_be_bytes());
    profile[12..16].copy_from_slice(class);
    profile[16..20].copy_from_slice(space);
    profile[20..24].copy_from_slice(pcs);
    profile[36..40].copy_from_slice(b"acsp");
    profile.extend_from_slice(&(tags.len() as u32).to_be_bytes());
    let mut offset = 128 + 4 + 12 * tags.len();
    let mut body = Vec::new();
    for (signature, data) in tags {
        profile.extend_from_slice(signature);
        profile.extend_from_slice(&(offset as u32).to_be_bytes());
        profile.extend_from_slice(&(data.len() as u32).to_be_bytes());
        body.extend_from_slice(data);
        while body.len() % 4 != 0 {
            body.push(0);
        }
        offset = 128 + 4 + 12 * tags.len() + body.len();
    }
    profile.extend_from_slice(&body);
    let size = profile.len() as u32;
    profile[0..4].copy_from_slice(&size.to_be_bytes());
    profile
}

/// ICC.1's `s15Fixed16Number`, big-endian.
fn s15_16(value: f64) -> [u8; 4] {
    (((value * 65536.0).round() as i32) as u32).to_be_bytes()
}

/// An `XYZType` tag.
fn icc_xyz(x: f64, y: f64, z: f64) -> Vec<u8> {
    let mut tag = b"XYZ \0\0\0\0".to_vec();
    for value in [x, y, z] {
        tag.extend_from_slice(&s15_16(value));
    }
    tag
}

/// A `curv` tag of one entry: a pure gamma, in u8Fixed8.
fn icc_gamma(gamma: f64) -> Vec<u8> {
    let mut tag = b"curv\0\0\0\0".to_vec();
    tag.extend_from_slice(&1u32.to_be_bytes());
    tag.extend_from_slice(&((gamma * 256.0).round() as u16).to_be_bytes());
    tag
}

/// The CMYK image's profile in [`icc_page`]: a printer profile whose one
/// `mft2` table takes four inks to v2's legacy 16-bit Lab over a grid of five
/// points an axis, its input and output stages the identity.
///
/// Each node is a profile's numbers rather than a measured press: the light
/// each ink leaves, scaled by what the black ink leaves, then a lightness and
/// two opponent axes of it. Built from additions and products alone, which
/// IEEE 754 rounds alike on every target, so the profile is the same bytes
/// everywhere. Full ink of all four is lightness 1.5, near black, where sRGB's
/// encoding is steepest.
fn icc_cmyk_lab_profile() -> Vec<u8> {
    const GRID: usize = 5;
    let mut tag = b"mft2\0\0\0\0".to_vec();
    tag.extend_from_slice(&[4, 3, GRID as u8, 0]);
    // The matrix, which an `A2B*` tag never applies.
    for row in 0..3 {
        for column in 0..3 {
            tag.extend_from_slice(&s15_16(if row == column { 1.0 } else { 0.0 }));
        }
    }
    tag.extend_from_slice(&2u16.to_be_bytes());
    tag.extend_from_slice(&2u16.to_be_bytes());
    for _ in 0..4 {
        tag.extend_from_slice(&0u16.to_be_bytes());
        tag.extend_from_slice(&u16::MAX.to_be_bytes());
    }
    // The grid, the last ink (black) varying fastest.
    for index in 0..GRID.pow(4) {
        let mut ink = [0.0f64; 4];
        let mut rest = index;
        for slot in ink.iter_mut().rev() {
            *slot = (rest % GRID) as f64 / (GRID - 1) as f64;
            rest /= GRID;
        }
        let [c, m, y, k] = ink;
        let black = 1.0 - 0.92 * k;
        let red = (1.0 - 0.85 * c) * black;
        let green = (1.0 - 0.8 * m) * black;
        let blue = (1.0 - 0.75 * y) * black;
        let l = 100.0 * (0.3 * red + 0.59 * green + 0.11 * blue);
        let a = 90.0 * (red - green);
        let b = 70.0 * (0.5 * (red + green) - blue);
        // L* over 0..100 and a*, b* plus 128 over 0..255, each to 0..0xFF00.
        let encode = |v: f64| (v.round().clamp(0.0, 65535.0) as u16).to_be_bytes();
        tag.extend_from_slice(&encode(l / 100.0 * 65280.0));
        tag.extend_from_slice(&encode((a + 128.0) / 255.0 * 65280.0));
        tag.extend_from_slice(&encode((b + 128.0) / 255.0 * 65280.0));
    }
    for _ in 0..3 {
        tag.extend_from_slice(&0u16.to_be_bytes());
        tag.extend_from_slice(&u16::MAX.to_be_bytes());
    }
    icc_profile_bytes(
        b"prtr",
        b"CMYK",
        b"Lab ",
        &[(*b"A2B0", tag), (*b"wtpt", icc_xyz(0.9642, 1.0, 0.8249))],
    )
}

/// The RGB image's and the fill's profile in [`icc_page`]: sRGB's primaries
/// adapted to D50 as `rXYZ`, `gXYZ` and `bXYZ`, under three gammas of 2.2.
fn icc_rgb_profile() -> Vec<u8> {
    icc_profile_bytes(
        b"mntr",
        b"RGB ",
        b"XYZ ",
        &[
            (*b"rXYZ", icc_xyz(0.436_065, 0.222_488, 0.013_916)),
            (*b"gXYZ", icc_xyz(0.385_147, 0.716_873, 0.097_076)),
            (*b"bXYZ", icc_xyz(0.143_066, 0.060_607, 0.714_096)),
            (*b"rTRC", icc_gamma(2.2)),
            (*b"gTRC", icc_gamma(2.2)),
            (*b"bTRC", icc_gamma(2.2)),
            (*b"wtpt", icc_xyz(0.9642, 1.0, 0.8249)),
        ],
    )
}

/// The grey image's profile in [`icc_page`]: one `kTRC` of gamma 1.8 into XYZ.
fn icc_grey_profile() -> Vec<u8> {
    icc_profile_bytes(
        b"mntr",
        b"GRAY",
        b"XYZ ",
        &[
            (*b"kTRC", icc_gamma(1.8)),
            (*b"wtpt", icc_xyz(0.9642, 1.0, 0.8249)),
        ],
    )
}

/// The committed fingerprints.
///
/// Every entry is a claim that this page renders to these exact bytes on
/// every supported target. Changing one is a deliberate act; see the module
/// documentation for which of the two failures you are looking at.
///
/// # The book hash moved once, deliberately
///
/// `352adfa4…` became `ed6ba37c…` when EPUB output gained a **structure
/// tree**: `/MarkInfo`, `/StructTreeRoot`, a `/ParentTree`, `/StructParents`
/// on every page, and a `BDC`/`EMC` pair around every run. None of that is on
/// a rendered page — the raster fingerprints did not move and could not have —
/// which is exactly the class of change this hash exists to catch, and the
/// same reason milestone 5's annotations are named above it.
///
/// **Three hashes moved and no raster one did**, which is the shape that says
/// it was one change: the synthesised book and the 432x648 page box moved to
/// the *same* value, because they are the same bytes, and the 600x800 box to
/// its own. A structure tree that had touched the page content would have
/// moved a raster fingerprint too, and none of them shifted.
///
/// # Eight raster hashes moved once, deliberately, and eleven did not
///
/// *15 September 2026, with ruling 5's region row.* `fill` used to hold an
/// edge's slope as a whole number of 1/256 pixel per sub-scanline, which
/// truncated every slope below one pixel of x per sixteen of y to **zero** and
/// left every steeper edge walking `h/16` pixels off the line over an edge `h`
/// tall; and it truncated an edge's x toward zero rather than taking the
/// nearest unit. Both are fixed, `analytic_coverage.rs` adjudicates the fix
/// against the line's own equation rather than against a picture, and the
/// eight pages here that rasterise a path or a glyph moved.
///
/// The shape of the move is the evidence that it is the one change, so it is
/// recorded rather than described. Pixels differing, and the worst component
/// difference of 255, between the previous entry and this one:
///
/// | Page | Pixels | Of | Worst |
/// | --- | ---: | ---: | ---: |
/// | `curves` | 786 | 13 000 | 239 |
/// | `epub` | 22 042 | 279 936 | 109 |
/// | `text` | 814 | 20 000 | 74 |
/// | `tiling` | 1 621 | 9 600 | 182 |
/// | `mesh` | 305 | 9 600 | 53 |
/// | `pattern` | 103 | 9 600 | 20 |
/// | `optional` | 37 | 9 600 | 10 |
/// | `xps` | 154 | 484 704 | 24 |
///
/// *Re-measured on the committed tree before this entry was written, and the
/// eight rows all moved by a few pixels from the draft that first carried
/// them: 789, 21 612, 799, 1 601, 306, 101, 40, 149, and a worst of 183 for
/// `tiling`. The draft's numbers came from a working tree that still had a
/// clamp in `build_edges` that the committed one does not. A table nobody
/// re-runs is a dated measurement (ruling 13's own distinction), so the date
/// above is load-bearing and the numbers are the tree's, not a previous
/// tree's.*
///
/// The slope is almost all of it. Taking the nearest unit rather than the one
/// below accounts for the rest and never for more than **two** levels: on its
/// own it moves 139 pixels of `curves`, 8 825 of `epub`, 369 of `text`, 432 of
/// `tiling`, 85 of `mesh`, 26 of `pattern`, 14 of `optional` and 85 of `xps`.
///
/// **`shading`, `blend`, `image`, `transparency`, `jbig2`, `jpx`, `cbz` and the
/// four `analytic_` pages did not move at all**, which is the half that says it
/// was the scanline filler: those pages are sampled or composited per pixel and
/// never ask `fill` for a coverage. A change that had reached the compositor,
/// the colour path or a decoder could not have left them alone.
///
/// They moved a **second** time, in the same three places and again with no
/// raster movement, when the tree became document-level: an element's kids may
/// now name different pages, so a paragraph broken across a page break is one
/// `/P` rather than two and a kid on another page is written as an `/MCR`
/// dictionary. That is what closed the float reading-order row -- Beowulf
/// conserves exactly in logical order where content order still shows 2 182 --
/// and it changes which objects the file holds without changing one glyph.
///
/// *October 2026, the tagged-writing row.* They moved a **third** time, in the
/// same three places and again with no raster movement, when the EPUB path
/// began writing the book's `dc:language` as the catalog's `/Lang` (14.9.2):
/// `dcd5912d…` became `1517adfb…` and `51748067…` became `36a2c5e1…`. That one
/// entry is the whole of the move, and it was measured rather than argued:
/// with only the `set_language` call removed, the three hashes are the old
/// ones exactly. The book's chapters declare `lang="en"`, which is the book's
/// own language, so no element carries a `/Lang` of its own, and the book's
/// only picture is an SVG cover this build refuses, so no `/Figure` is drawn.
///
/// And a **fourth** time, the same way, when each `<a>` holding an annotation
/// became a `/Link` element with an `/OBJR` to it and the annotation a
/// `/StructParent`: `1517adfb…` became `e0f94b04…` and `36a2c5e1…` became
/// `df84fe61…`. The book's eight annotations are unchanged — counted as
/// `/Subtype /Link`, since the bare name also counts the seven `/S /Link`
/// elements that hold them and their marked content — and no raster hash
/// moved.
///
/// And a **fifth**, when the EPUB path began writing an element's XHTML name
/// where its standard type would lose it (`/S /section`, `/S /em`), with a
/// `/RoleMap` saying what each is: `e0f94b04…` became `bcc9bb59…` and
/// `df84fe61…` became `3b288a03…`. Measured as the third was: with only the
/// role registration disabled, the hashes are the fourth move's exactly.
///
/// The CSS and shaping work merged beside it in the same wave — paint
/// effects, counters, `text-transform`, right-to-left lines, CID-keyed
/// fallback text — moved neither hash: the merged tree produces the fifth
/// move's two values exactly, because this book uses none of those properties
/// and none of its text is right-to-left. (Its non-breaking hyphen and its
/// Japanese line are outside WinAnsi, and are drawn in a fallback font, but
/// the book sets no `word-spacing` and justifies nothing, so writing the
/// overflow font at `0 Tw` moved neither hash either: a word spacing of zero
/// is written as it always was.) The new values
/// were produced on `x86_64-unknown-linux-gnu` and reproduced under
/// `wasm32-wasip1` before they were committed.
const GOLDEN: &[Fixture] = &[
    // The floors are about half of what each page paints today: 1486, 2363,
    // 9600, 3600 and 3230 pixels, 1985 for `type42` and 1268 for
    // `metric_matched`.
    Fixture {
        name: "text",
        build: text_page,
        open: Open::Closed,
        options: RenderOptions::default,
        least_ink: 700,
    },
    // The `text` page, its font selected by graphics states: the same ink.
    Fixture {
        name: "gs_text",
        build: gs_text_page,
        open: Open::Closed,
        options: RenderOptions::default,
        least_ink: 700,
    },
    Fixture {
        name: "curves",
        build: curves_page,
        open: Open::Closed,
        options: RenderOptions::default,
        least_ink: 1100,
    },
    Fixture {
        name: "shading",
        build: shading_page,
        open: Open::Closed,
        options: RenderOptions::default,
        least_ink: 4500,
    },
    Fixture {
        name: "blend",
        build: blend_page,
        open: Open::Closed,
        options: RenderOptions::default,
        least_ink: 1700,
    },
    Fixture {
        name: "pattern",
        build: pattern_page,
        open: Open::Closed,
        options: RenderOptions::default,
        least_ink: 1600,
    },
    // 4922 today, and most of it is inside layers that are *on*, so this
    // floor is the guard against over-suppression: hiding the two visible
    // layers drops the page to about 1300. Under-suppression is the opposite
    // failure and adds ink — a flat red 9600-pixel page — which no floor can
    // catch and the hash catches immediately.
    Fixture {
        name: "optional",
        build: optional_content_page,
        open: Open::Closed,
        options: RenderOptions::default,
        least_ink: 2400,
    },
    // 5262 today, out of 19 200. The five placements are disjoint, so this
    // floor is also a guard against one of them silently drawing nothing:
    // losing the rotated placement or either of the two magnified ones takes
    // the page below it.
    Fixture {
        name: "image",
        build: image_page,
        open: Open::Closed,
        options: RenderOptions::default,
        least_ink: 2600,
    },
    // 8066 today, of 9600. The floor guards over-suppression: a soft mask
    // that hides everything, or a group that composites nothing back, takes
    // the masked band's 4600 pixels off this page and lands under it. The
    // opposite failure *adds* ink -- a `/BC` defaulted to white uncovers the
    // twenty columns outside the mask group's box -- which no floor can catch
    // and the hash catches at once (the same asymmetry gap 06 recorded).
    Fixture {
        name: "transparency",
        build: transparency_page,
        open: Open::Closed,
        options: RenderOptions::default,
        least_ink: 4000,
    },
    // 4488 today, of 9600, and most of it is the wedge's lattice. The floor
    // is the guard against the fill's cells failing to repeat: one row and
    // one column of them is already under it. It does *not* reach the
    // uncoloured stroke, which is only about six hundred pixels — that half
    // is the hash's, and so is the opposite failure of a cell spilling past
    // its box, which adds ink rather than losing it.
    Fixture {
        name: "tiling",
        build: tiling_page,
        open: Open::Closed,
        options: RenderOptions::default,
        least_ink: 2200,
    },
    // The frame is thin, so this page paints little relative to its area and
    // the floor sits close to what it draws. That is the point: a JBIG2
    // decode that lost typical prediction, or a refusal that started firing,
    // returns *no* image at all and this drops to zero. The opposite failure
    // — the polarity inverted — fills almost the whole page instead, and the
    // hash catches that at once.
    Fixture {
        name: "jbig2",
        build: jbig2_page,
        open: Open::Closed,
        options: RenderOptions::default,
        least_ink: 900,
    },
    // 9 311 today, of 9 600: the three `sh` bands cover the page between them
    // and only the bowed edges of the Coons patch leave any white. The floor
    // guards the failure a hash cannot describe -- one of the four types
    // silently painting nothing, which takes a whole third of the page out and
    // lands well under it. The opposite failure, a mesh spilling past the clip
    // its `sh` was given, *adds* ink and is the hash's to catch.
    Fixture {
        name: "mesh",
        build: mesh_page,
        open: Open::Closed,
        options: RenderOptions::default,
        least_ink: 4600,
    },
    // 5 180 today, of 9 600: three disjoint 1 728-pixel rectangles, less the
    // four corner pixels of the gradient that come out pure white.
    //
    // **This floor is weaker than the others here and it is worth saying why
    // rather than letting it look like the same guard.** Both of this codec's
    // failure modes paint. A refusal draws ruling 2's placeholder, which is
    // grey; a wrong decode draws a plausible photograph, which is the whole
    // hazard JPEG 2000 carries and has just as much ink in it as a right one.
    // So no ink count can see either, and this fixture leans on its hash
    // almost entirely -- which is the reason it exists.
    //
    // What the floor does catch is coarser and still worth having: one of the
    // three rectangles not being painted at all, which is where a resource or
    // a filter-chain change lands rather than a decoder one. Losing any one
    // takes the page to 3 452.
    Fixture {
        name: "jpx",
        build: jpx_page,
        open: Open::Closed,
        options: RenderOptions::default,
        least_ink: 3600,
    },
    // 1 403 today, of 1 600: the indexed picture covers the whole page and the
    // 197 pixels on the two transparent palette indices are what leaves any
    // white at all.
    //
    // This floor is doing two jobs rather than one. It guards the ordinary
    // failure -- a page that stops drawing -- and it guards the one this
    // fixture is uniquely exposed to: **a page that became a placeholder**.
    // Every route into this document can fail into ruling 2's neutral grey,
    // which is 0xBF on all three channels and therefore counts as ink on every
    // pixel of the page. So the floor cannot see that one, and the direction
    // that *can* is the other way: 8.9.6.4's `/Mask` ignored paints the two
    // transparent indices as their palette colours and takes this page to a
    // full 1 600. The hash catches that, as it catches the grey.
    #[cfg(feature = "comics")]
    Fixture {
        name: "cbz",
        build: cbz_page,
        open: Open::Closed,
        options: RenderOptions::default,
        least_ink: 700,
    },
    // 20 333 today, of 484 704: a 612 x 792 page, most of it white.
    //
    // The floor is doing three jobs here rather than the usual one, because
    // this page has three independent halves and a hash cannot say which of
    // them stopped.
    //
    // The picture the `ImageBrush` paints is the bulk of the ink. A pattern
    // whose matrix is wrong puts it off the sheet entirely — which is
    // milestone 8's own defect, and the page rendered *plausibly* with it,
    // because the text was still there. That failure is the one this floor is
    // set to catch: losing the picture takes the page under it.
    //
    // The glyph run is small in pixels and cannot be floored on its own, so
    // it is guarded the other way, by `fingerprint`'s `UnreadableFont` check:
    // the ODTTF key arithmetic failing does not paint grey, it paints nothing
    // and warns.
    //
    // And a page that became ruling 2's placeholder is grey rather than white,
    // so it counts as ink on every one of the 484 704 pixels and no floor can
    // see it. That direction is the hash's, as it is for `cbz`.
    #[cfg(feature = "xps")]
    Fixture {
        name: "xps",
        build: xps_package,
        open: Open::Closed,
        options: RenderOptions::default,
        least_ink: 10_000,
    },
    // 44 483 today, of 279 936: page **3** of seven, which is the first page of
    // chapter one and the densest page of running text the book has. Pages 0
    // to 2 are a cover this build refuses as SVG, a title page and a navigation
    // document, and none of them would notice if line breaking stopped working.
    //
    // The floor is doing a job no other floor here does. A reflowable book has
    // two independent ways to come out empty and a hash cannot tell them
    // apart: **the text may fail to lay out**, which leaves the page white, and
    // **the face may fail to arrive**, which leaves it white as well. The
    // second is guarded by `fingerprint`'s `UnreadableFont` check and by
    // [`book_face`]; this floor guards the first, and it guards it in the
    // direction a hash cannot — losing the paragraphs after the heading takes
    // this page to about 3 000.
    //
    // The opposite failure adds ink: a page box ignored sets the whole chapter
    // on one page, and the hash catches that at once.
    #[cfg(feature = "epub")]
    Fixture {
        name: "epub",
        build: epub_book,
        open: Open::Book {
            page: (432.0, 648.0),
            at: 3,
        },
        options: RenderOptions::default,
        least_ink: 22_000,
    },
    // ---- the analytic pages (milestone 2 of design/render-verification.md) --
    //
    // `render_analytic.rs` holds each of these four to the equation ISO 32000
    // publishes for it, per pixel, over the whole page. What it cannot say is
    // that the same page comes out the same on wasm32 and on x86_64 — that is
    // this file's claim, and these are the fixtures where the two tiers meet:
    // the bytes hashed here are the bytes that file evaluates, through
    // `render_support`, rather than a second page built to look like them.
    Fixture {
        name: "analytic_axial",
        build: axial_page,
        open: Open::Closed,
        options: RenderOptions::default,
        least_ink: 128,
    },
    Fixture {
        name: "analytic_radial",
        build: radial_page,
        open: Open::Closed,
        options: RenderOptions::default,
        least_ink: 100,
    },
    Fixture {
        name: "analytic_blend",
        build: blend_grid_page,
        open: Open::Closed,
        options: RenderOptions::default,
        least_ink: 800,
    },
    Fixture {
        name: "analytic_image",
        build: analytic_image_page,
        open: Open::Closed,
        options: RenderOptions::default,
        least_ink: 64,
    },
    // The page paints every one of its 9 600 pixels; the floor is half.
    Fixture {
        name: "default_spaces",
        build: default_spaces_page,
        open: Open::Closed,
        options: RenderOptions::default,
        least_ink: 4800,
    },
    // The stroker's whole pen: every cap and join, a miter past its limit,
    // dashes at two phases along a curve, and an even-odd star. The page
    // paints about 3 000 of its 11 921 pixels; the floor is half.
    Fixture {
        name: "strokes",
        build: pen_page,
        open: Open::Closed,
        options: RenderOptions::default,
        least_ink: 1500,
    },
    // 5 759 today, of 15 345: one raster of one-bit samples five ways, each at
    // four sizes (`render_support::bilevel_page`), and the floor is about
    // half. Every row reaches the sampler through the one-bit sample loop, so
    // a loop that stops drawing takes the page under it. A row drawn as its
    // own negative keeps its ink, and a refusal paints a grey placeholder
    // that counts as ink, so both of those are the hash's to catch.
    Fixture {
        name: "bilevel",
        build: bilevel_page,
        open: Open::Closed,
        options: RenderOptions::default,
        least_ink: 2_800,
    },
    // Every pixel of the 9 600 is a converted sample or the fill, none of
    // them white, and the floor is about half: a page that loses its two
    // pictures of inks, or all three 40 x 40 pieces under them, lands under
    // it. A picture converted as the wrong space keeps its ink, so that is
    // the hash's.
    Fixture {
        name: "icc",
        build: icc_page,
        open: Open::Closed,
        options: RenderOptions::default,
        least_ink: 5_000,
    },
    // A baseline and a progressive 4:2:0 JPEG, both odd-sized, each drawn at
    // exactly a half, a quarter and an eighth of its size — one flipped, one
    // quarter-turned, one clipped (`render_support::jpeg_minified_page`) — so
    // each is decoded at the scale it is drawn at. The six draws cover about
    // 4 300 of the page's 18 683 pixels; the floor is under half of that, and
    // a draw that stops decoding takes the page under it.
    Fixture {
        name: "jpeg_minified",
        build: jpeg_minified_page,
        open: Open::Closed,
        options: RenderOptions::default,
        least_ink: 2_000,
    },
    // Six JPEG 2000 codestreams of both wavelets, two of them odd-sized and
    // one of subsampled components, each drawn at the sizes that drop one
    // level and two — one flipped, one quarter-turned, one sheared, two
    // clipped, one past the levels it has
    // (`render_support::jpx_minified_page`) — so each is decoded with the
    // levels its size drops. The ten draws cover about 1 200 of the page's
    // 7 680 pixels; the floor is under half of that, and a draw that stops
    // decoding takes the page under it.
    Fixture {
        name: "jpx_minified",
        build: jpx_minified_page,
        open: Open::Closed,
        options: RenderOptions::default,
        least_ink: 550,
    },
    // Each rendering intent's transform (8.6.5.8): in each of four columns,
    // under one of Table 69's intents by `ri`, a fill, a 2 x 2 image and an
    // axial shading `sh` paints, all in an `ICCBased` space over a profile
    // carrying a table for each intent on a warm paper
    // (`render_support::intents_page`). Every one of the page's 9 600 pixels
    // is painted and the floor is half: a column that stops painting takes
    // the page under it, and one painted in the wrong intent keeps its ink,
    // which is the hash's to catch.
    Fixture {
        name: "intents",
        build: intents_page,
        open: Open::Closed,
        options: RenderOptions::default,
        least_ink: 4_800,
    },
    // Unembedded Adobe-Japan1 fonts drawn by a substituted face, read by
    // character (FT-01.3): `日本語A` under `UniJIS-UTF16-H` through the
    // collection's inverted `UniJIS-UTF32-H`, each its own quarter of the em
    // where the CID read as a glyph number would fill it, and `、` under
    // `UniJIS-UTF16-V` through `UniJIS-UTF32-V` and the face's `vert`
    // (`render_support::substituted_cjk_page`). The five boxes cover about
    // 2 200 pixels and the floor is under half: a character drawn as
    // `.notdef` paints a ninth to a quarter of its box, which the floor may
    // miss, and one read by CID fills its em, both the hash's. A build
    // without the predefined CMaps cannot reach a CID's character and draws
    // none of it, so the fixture is the `cmap-predefined` feature's.
    #[cfg(feature = "cmap-predefined")]
    Fixture {
        name: "substituted_cjk",
        build: substituted_cjk_page,
        open: Open::Substituted,
        options: RenderOptions::default,
        least_ink: 1_000,
    },
    // Unembedded Symbol and ZapfDingbats fonts drawn by a substituted face,
    // each code by its glyph name (FT-03.4): every code of both built-in
    // encodings, 377, alone in its cell, through the face's `post` names
    // (`render_support::symbols_page`), each glyph a box of its own size. The
    // boxes cover about 39 000 of the page's 245 760 pixels and the floor is
    // half: a code that draws `.notdef` paints four pixels where its box
    // painted up to 407, and one drawn as another glyph keeps its ink, which
    // is the hash's.
    Fixture {
        name: "substituted_symbols",
        build: symbols_page,
        open: Open::Symbolic,
        options: RenderOptions::default,
        least_ink: 19_000,
    },
    // An `/MMType1` font embedding a two-axis, four-master Type 1 program,
    // drawn at the instance its `/BaseFont` names (FT-10.5): the design
    // vector read from the name, normalised through the program's maps, the
    // masters weighted by their corners and blended by othersubrs 14 to 16,
    // on every target. The two glyphs cover about 660 pixels and the floor is
    // under half: a glyph drawn at another instance keeps most of its ink,
    // which is the hash's, and one not drawn at all paints none.
    Fixture {
        name: "multiple_master",
        build: multiple_master_page,
        open: Open::Closed,
        options: RenderOptions::default,
        least_ink: 300,
    },
    // A page of a generated book set in `hyphens: auto` in British English
    // (FT-15.7, `hyphenated_book`), in a build with the dictionaries: its
    // lines broken at the `en-GB` dictionary's points, and at least one of
    // them ending at one, which `opened` asserts before the page is hashed.
    // About twenty lines of some forty characters fill its 216 x 288 pt of
    // text, and a page of running text in this face paints some sixteen
    // pixels a character (the `epub` page's density), so the floor is under
    // a third of that: a page that stops laying out its paragraph lands
    // under it, and one laid out with no hyphen keeps its ink and fails the
    // line-end assertion instead.
    #[cfg(all(feature = "epub", feature = "hyphenation"))]
    Fixture {
        name: "hyphenation",
        build: hyphenated_book,
        open: Open::Hyphenated {
            page: (288.0, 360.0),
            at: 0,
        },
        options: RenderOptions::default,
        least_ink: 4_000,
    },
    // A colour face's glyphs written as Type 3 procedures (FT-06.16): a
    // `COLR` version 1 graph — a reflected linear gradient multiplied over a
    // padded radial one with a translucent stop, a calculator function each,
    // a soft mask and a blend mode — an `sbix` PNG with an alpha, and an
    // `SVG ` element of a path, a gradient and a `<use>`, through
    // `colour_support::colour_glyphs_page`. The three glyphs cover about 2 400
    // of the page's 16 000 pixels and the floor is under half: a glyph drawn
    // as its outline keeps some ink, which is the hash's, and one drawn as
    // nothing paints none.
    #[cfg(feature = "svg")]
    Fixture {
        name: "colour_glyphs",
        build: colour_support::colour_glyphs_page,
        open: Open::Closed,
        options: RenderOptions::default,
        least_ink: 1_000,
    },
    // A fill, a glyph, an image, a shading and a group overprinting process
    // and spot inks (RC-03), rendered with overprint simulated: a page hashed
    // with options of its own.
    Fixture {
        name: "overprint",
        build: overprint_page,
        open: Open::Closed,
        options: simulating_overprint,
        // All 2 400 of its pixels are inked today: the process backdrop
        // covers the page.
        least_ink: 1_200,
    },
    // The `text` page with its stems darkened (FT-04a.4): every glyph, at 14
    // and 9 pixels an em, moved outward before it is filled.
    Fixture {
        name: "darkened_text",
        build: text_page,
        open: Open::Closed,
        options: darkening_stems,
        least_ink: 700,
    },
    // Liberation Sans hinted by its own programs and drawn without
    // antialiasing (FT-04b.14): every glyph fitted to the grid at 16, 11 and
    // 8 pixels an em, every pixel whole or empty.
    Fixture {
        name: "hinted_text",
        build: hinted_text_page,
        open: Open::Closed,
        options: hinting_monochrome,
        least_ink: 400,
    },
    // The committed variable faces through the builder (FT-05.16): the
    // `glyf` face at a named instance and at coordinates no instance names,
    // and the CFF2 face at a named instance, each embedded as its static
    // instance, so the instance's outlines are what any reader draws. The
    // three lines cover about 1 450 pixels and the floor is under half: a
    // line drawn at another instance keeps most of its ink, which is the
    // hash's, and one not drawn paints none.
    Fixture {
        name: "variable_instances",
        build: variable_instances_page,
        open: Open::Closed,
        options: RenderOptions::default,
        least_ink: 700,
    },
    // The committed CFF2 face itself in `/FontFile3`, drawn at its default
    // instance through a simple and a composite font (FT-05.13). The two
    // lines cover about 750 pixels and the floor is under half: a face that
    // stops reaching the CFF2 reader draws nothing.
    Fixture {
        name: "variable_cff2",
        build: variable_cff2_page,
        open: Open::Closed,
        options: RenderOptions::default,
        least_ink: 350,
    },
    // Three fonts over Type 42 programs (FT-10.3), each its line, read
    // through the face's `cmap`, by name and by CID: a route that stops
    // reaching its glyphs draws no line, which takes the page under the floor.
    Fixture {
        name: "type42",
        build: type42_page,
        open: Open::Closed,
        options: RenderOptions::default,
        least_ink: 1_000,
    },
    // An unembedded font drawn by a metric-matched substitute (FT-14.6):
    // every glyph emboldened, scaled, fitted and sheared. A transform that
    // stops applying moves the hash; a substitute that stops drawing takes
    // the page under the floor.
    Fixture {
        name: "metric_matched",
        build: metric_matched_page,
        open: Open::Matched,
        options: RenderOptions::default,
        least_ink: 600,
    },
    // A page with one edit of each kind made to it (ED-01.18, `edited_page`),
    // which holds each to being there before anything hashes it.
    Fixture {
        name: "edited",
        build: edited_page,
        open: Open::Closed,
        options: RenderOptions::default,
        least_ink: 25_000,
    },
    // A page set in five fallback faces through the producing path
    // (FT-02.7, `fallback_produced_page`), in a build with the faces: a line
    // each of Armenian, Georgian, Ethiopic and Cherokee, and one of
    // mathematics, each embedded in the face the lookup gives it. The page
    // asserts it embeds two fallback faces at least, so the hash is about
    // them; a page whose faces stop drawing lands under the floor.
    #[cfg(all(feature = "fallback-fonts", feature = "html"))]
    Fixture {
        name: "fallback_produced",
        build: fallback_produced_page,
        open: Open::Closed,
        options: RenderOptions::default,
        least_ink: 100,
    },
    // The same scripts' glyphs drawn through the reading path
    // (`fallback_read_page`): an unembedded simple font no substitute draws,
    // each glyph drawn in the face the lookup gives its character, which the
    // page asserts of each glyph's ink before anything hashes it.
    #[cfg(feature = "fallback-fonts")]
    Fixture {
        name: "fallback_read",
        build: fallback_read_page,
        open: Open::Closed,
        options: RenderOptions::default,
        least_ink: 100,
    },
];

/// The committed render fingerprint of every page in [`GOLDEN`], by name.
///
/// `rendering_is_stable_across_targets` holds each page's render to it, and
/// `banded_rendering_reproduces_every_fingerprint` holds the same page drawn
/// in four bands to the same value.
const FINGERPRINTS: &[(&str, &str)] = &[
    // Moved twice in August 2026. First because the old value was the hash
    // of a blank page, the fixture having named a standard-14 font and
    // embedded no outlines for the engine to draw.
    //
    // Then with gap 13, which made the quadratic a path verb of its own:
    // four of this face's six shapes carry off-curve points, and every one
    // of them used to be raised to a cubic before it was flattened. The
    // curve is the same curve either way, so the move is small and it is
    // arithmetic only — 7 of 20 000 pixels, each by exactly one level of
    // 255 on all three channels, with the ink count and the ink bounding
    // box unchanged. wasm32 and x86_64 agreed on the new value, which is
    // what says this is a rendering change and not a determinism bug.
    (
        "text",
        "be52a29bdb29eee9a3c184683fd7d0f3ef8570127dd0f799f5b8eef1e8e1265c",
    ),
    // Moved September 2026, deliberately, and not because two targets
    // disagreed. The fixture's red triangle is `20 20 m 60 75 l 100 25 l
    // f` -- an **open** subpath, filled -- and until then the filler built
    // only the two edges the path states, so the third side of the
    // triangle was missing and the old hash had that defect baked in.
    // ISO 32000-1 8.5.3.1 closes every open subpath before a fill (8.5.4
    // before a clip); `an_open_subpath_is_closed_before_it_is_filled_or_clipped`
    // in `tinker-pdf-render` holds the new behaviour by half-plane
    // arithmetic, and the new value agreed on x86_64 and wasm32-wasip1.
    // No other fingerprint here moved, and instrumenting the filler over
    // all nineteen pages -- tiling cells included -- found this triangle
    // the only open subpath any of them fills or clips.
    (
        "curves",
        "414e3f05ee05718fc243993506458dcb0f8aca243cdff7bf21bd059a6f1e9f55",
    ),
    (
        "shading",
        "c68813d867ee97002822f8316d91443976f316833e11c064642b52de2465f709",
    ),
    (
        "blend",
        "356213a08456233be801103e9cd41dc94cb4e06074ad2a7b8fe2b0c4f6dda0e4",
    ),
    // Added August 2026 with gap 07; no existing fixture reached
    // `fill_with_pattern` at all.
    (
        "pattern",
        "985c60553486db273446e8650c95242ab6d7ecc8c9d5cb1585a4b661190f33b6",
    ),
    // Added August 2026 with gap 06. No existing fixture has an
    // `/OCProperties`, so none of them would move if 8.11 stopped working.
    (
        "optional",
        "e2e801543a390458985e5f42aa3e7526ef8af413e24234dfbd0252904e65a6a8",
    ),
    // Added August 2026 with gap 12. No existing fixture drew an image,
    // so the whole of image sampling — every row of the policy matrix,
    // the bilinear weights and the pyramid — was outside what this file
    // measured.
    //
    // Re-recorded August 2026 when minification stopped interpolating and
    // started averaging: 0.77 % of this page's pixels moved, mean 0.001,
    // worst 0.24, all of it the one minified placement. The new value is
    // the *correct* one and the old was not, which this file could never
    // have said on its own — a fingerprint pins the engine against itself,
    // so it reports that an answer changed and never that it was wrong.
    // `tinker-pdf-raster/tests/analytic_sampling.rs` is what says which.
    //
    // Re-recorded again when the box-filter pyramid stopped engaging below
    // 128:1 and the destination pixel's true source rectangle began to be
    // integrated instead. `pdfcmp` between the two renders of this page:
    // **0.0833 % of pixels differ at all, worst 1 level of 255, none by
    // more than twelve** — the minified placement again, and only it. The
    // same caveat as above applies and the same file answers it, now with
    // `a_downscale_agrees_with_itself_at_twice_the_scale`, which fails by
    // eight levels if the pyramid is put back.
    (
        "image",
        "33c71f2d05f951f3bf604eab03d9968c6f7245a8f8f86209410ded99670574db",
    ),
    // Added August 2026 with gap 11. Groups, isolation, knockout and an
    // ExtGState soft mask reach no other fixture here at all.
    (
        "transparency",
        "7679c48713abc8f05eb276e3d161dfdda94494443da821d3f424230eb0b80714",
    ),
    // Added August 2026 with gap 09. The `pattern` fixture above is a
    // shading pattern, evaluated per pixel; nothing here reached a
    // rasterised cell, a lattice, or `PaintType 2`.
    (
        "tiling",
        "274c17e359636faacafe251c7f71ca3b48d85f98a7b2251642048ea8897b5bd6",
    ),
    // Added August 2026 with gap 17. Nothing above decodes a JBIG2
    // stream, and the MQ arithmetic coder underneath it is shared with
    // whatever gap 18 decides about JPEG 2000 -- so a change made for one
    // codec that shifted a row of the Qe table would, until now, have had
    // only the filter crate's own tests standing in front of it.
    (
        "jbig2",
        "2b430170b06618741ae1c6051f3fce687f716bc2655488a8cdf0956d173127c7",
    ),
    // Added August 2026 with gap 10. Nothing above draws a mesh, so the
    // whole of 8.7.4.5.5 to 8.7.4.5.8 -- the packed vertex stream, the
    // edge-flag continuation, patch subdivision and the Gouraud
    // rasteriser -- was outside what this file measured. The patch
    // subdivision is the part that most needs a cross-target claim: it
    // picks a *count* from a device-space measure, and a count that comes
    // out one different on another target is a different mesh rather than
    // a rounding difference.
    (
        "mesh",
        "7cd8040633751a4434af769fef4a8b66b8ab452a02e6b4e5a88c6cef2f00a016",
    ),
    // Added August 2026 with gap 18a. Nothing above decodes a JPEG 2000
    // stream, so the whole of T.800 -- the container, tier-2's packets,
    // tier-1's contexts over the MQ coder, dequantisation, both inverse
    // wavelets and Annex G's two colour transforms -- was outside what
    // this file measured. The 9/7 and the ICT are the reason it needs to
    // be: both are specified as decimal lifting constants and both are
    // computed here in `i32` planes at Q12 with `i64` constants at Q24,
    // a decision the plan made before any decoder code existed and
    // justified entirely by this property. A float on that path would
    // show up here and nowhere else.
    (
        "jpx",
        "4da27b74f85dbec9e9891499c2d082009cec5e838efeefc371d77e1bf0659de8",
    ),
    // Added August 2026 with gap 29 milestone 6, and the first entry here
    // whose document is *synthesised* rather than parsed -- so it is the
    // first that pins a producer and a consumer to each other rather than
    // only a renderer. Read `cbz_page`'s doc comment before treating a
    // move in this one as a rendering change: its blast radius is the ZIP
    // reader, the natural sort, the PNG routing table, the pass-through's
    // `/DecodeParms`, `DocumentBuilder` and `CosDocument`'s parse of what
    // it wrote, as well as the renderer every other row here covers.
    #[cfg(feature = "comics")]
    (
        "cbz",
        "9e92c73984cff79feef04dcc984c52f04beda91bf3087a50ce9c17b3fc275aea",
    ),
    // Added August 2026 with gap 30 milestone 9, and **the first entry here
    // whose input this repository did not author**: Microsoft's own XPS
    // serialiser wrote the package, and every other fixture above is bytes
    // assembled a few lines from its own entry. Read `xps_package`'s doc
    // comment before treating a move in this one as a rendering change --
    // its blast radius is the ZIP reader, the XML parser, the OPC layer,
    // the spine, the markup walk, the brush grammar, the ODTTF key
    // arithmetic, `DocumentBuilder` and `CosDocument`'s parse of what it
    // wrote, as well as the renderer every other row here covers.
    #[cfg(feature = "xps")]
    (
        "xps",
        "f9e8b854e570d421cf027f36ca887971b06e1d70da0f24622f5fea2d745180d3",
    ),
    // Added August 2026 with gap 31 milestone 13, and **the first entry
    // here whose page number is not a property of the file**: this is page
    // 3 of the seven a 432 x 648 box paginates
    // `pandoc-book-cover.epub` into, and a caller who passed 600 x 800
    // would get six pages and a different page 3. Read `epub_book`'s doc
    // comment before treating a move in this one as a rendering change --
    // its blast radius is the ZIP reader, the XML parser with milestone 2's
    // doctype mode, the OCF layer, the package document, the cascade, the
    // box tree, UAX #14's line breaker, fragmentation,
    // `DocumentBuilder`'s links and outline, and `CosDocument`'s parse of
    // what it wrote, as well as the renderer every other row here covers.
    #[cfg(all(feature = "epub", not(feature = "fallback-scripts")))]
    (
        "epub",
        "322a50fa507b8bae052a78e86e689ec5d7b99a76fb03f42fe915e9e7a4967fa8",
    ),
    // Where the build carries the `fallback-scripts` faces, Noto Sans draws
    // the page's NON-BREAKING HYPHEN (FT-02.5).
    #[cfg(all(feature = "epub", feature = "fallback-scripts"))]
    (
        "epub",
        "5f404a5e588d54a323b531425f5f1f74daae7a75d23ba3be1dabe47aa3b2608c",
    ),
    // Enrolled with the analytic tier's own pages (milestone 2). Their
    // right answer is an equation `render_analytic.rs` evaluates per pixel;
    // what a hash adds is that the equation comes out the same on every
    // target.
    (
        "analytic_axial",
        "487f59336860e7edeb1854aa566de4a5964f14d2ba67c464b990dee393e1f8a1",
    ),
    (
        "analytic_radial",
        "8966418e8e900c6aca4de8682702e615d5e68ea066cb3bc2c25352a535943204",
    ),
    (
        "analytic_blend",
        "e1d056a15ae8cb7f18fd1524dfcc419893f4a5283c2f56b3f7307380aee43560",
    ),
    (
        "analytic_image",
        "37360b0c61ca919d525b75922112580518965e5f4ad12d52ce75953f46061872",
    ),
    // Added October 2026 with K-02.2: the one page here that names a
    // default colour space (8.6.5.6), each of the three through its own
    // arithmetic — CalGray's `pow`, CalRGB's matrix and an ICC lookup
    // table. No other entry moved when it was added.
    (
        "default_spaces",
        "e05826b6d7c742938db2774628fba7a3fb70f872ecdc6af7c5815c251ceebe41",
    ),
    // The `text` page with its font selected by graphics states (8.4.5's
    // `/Font`): the same face, lines and pixels, so the `text` page's
    // fingerprint.
    (
        "gs_text",
        "be52a29bdb29eee9a3c184683fd7d0f3ef8570127dd0f799f5b8eef1e8e1265c",
    ),
    // The pen: no other page here dashes a stroke or draws a miter, a bevel or
    // a square cap, so this is the one that pins them.
    (
        "strokes",
        "2fb79647b749afcb45cb9bd4aa78d84101b88ab4fb1bacfd98351a185b0e9771",
    ),
    // One-bit images: DeviceGray plain and CCITT G4, under `/Decode [1 0]`, a
    // two-colour `/Indexed` palette and an `/ImageMask` in a fill colour, each
    // magnified, at 1:1 and minified 2:1 and 3:1 at fractional offsets. Every
    // bilevel path through the sample loops and the sampler draws on it, and
    // `render_regions.rs` tiles it.
    (
        "bilevel",
        "79a059cfb544d0b0a1b64c6aedafe7e70a64a821372a6fd245eae49327676f60",
    ),
    // ICC conversion through every model of profile the engine reads: a CMYK
    // image through a four-channel `mft2` into Lab, beside the same samples as
    // `/DeviceCMYK`, an RGB image and a fill through one matrix/TRC profile
    // and a grey-profile image. The CMYK picture is the one conversion here
    // that reads a lookup table through its integer grid (P-22.4), so the grid
    // reaches this value through that picture's pixels alone, each within the
    // grid's bound of the direct pipeline; `default_spaces`, whose
    // `/DefaultCMYK` is an `mft2` table too, is the other page it reaches.
    (
        "icc",
        "2317d632acc04051cee11aa82f92217e3b573edac16c3c5de56c6e11ab886537",
    ),
    // The reduced JPEG decodes: every scale a draw asks for — a half, a
    // quarter and an eighth — over a baseline and a progressive 4:2:0 frame
    // whose last block column and row are partly past the image, and the
    // reduced grid placed flipped, turned and clipped.
    (
        "jpeg_minified",
        "5ce875da5707e6071af772e4f259973ff72dad4a05b0d83f428cc5dbfe2f7c0a",
    ),
    // The reduced JPEG 2000 decodes: one level dropped and two, of the 5/3
    // and the 9/7, over images whose reduced grid's last sample stands for
    // less than a whole one and over subsampled components, placed flipped,
    // turned, sheared and clipped, and a draw whose size would drop a level
    // its codestream does not have.
    (
        "jpx_minified",
        "4a178afd772cccf04cbe99c026869bb1ab4c47c8c5b254eaee90e4b6bbcd069d",
    ),
    // A fill, an image and an axial shading through one table profile under
    // each of the four intents: each intent's table, and absolute
    // colorimetric's scaling by the media white, on every target.
    (
        "intents",
        "663a7abb023beb4db0f6c6296a7f7f076003fd12fefa08e4176f69cfaa1877f9",
    ),
    // A substituted face drawing unembedded Adobe-Japan1 text by character:
    // the inverted `Uni*-UTF32` tables, the face's `cmap` and its `vert`, on
    // every target, in a build with the predefined CMaps.
    #[cfg(feature = "cmap-predefined")]
    (
        "substituted_cjk",
        "cd107d384f3ade49b2128aedb5fcc79f773d7144c0516b3bf962c6061d1c3c5f",
    ),
    // A substituted face drawing every code of Symbol's and ZapfDingbats'
    // built-in encodings by its glyph name, through the face's `post`
    // names, on every target.
    (
        "substituted_symbols",
        "e62b3ae1e2514959be139ad84b4702f2b68fa7e3369669708ad415fa9604da78",
    ),
    // An `/MMType1` font's embedded multiple-master program drawn at the
    // instance its name gives, on every target.
    (
        "multiple_master",
        "5dd2a2c56f5280db6e299fbf1bf698bfbd47cd0b4f7e0da8cf46785aeed120b1",
    ),
    // A page of a generated book set in `hyphens: auto` in British English,
    // its lines broken at the vendored `en-GB` dictionary's points (FT-15.7):
    // the trie walk, the points joined to UAX #14's opportunities and the
    // hyphen drawn at a line's end, on every target. Held in a build with the
    // `hyphenation` feature, which the page needs; its value is a run's.
    #[cfg(all(feature = "epub", feature = "hyphenation"))]
    (
        "hyphenation",
        "3b37f4579a6fc8da4015861b0214eae04116a4cbbebea37927459eef60bcd863",
    ),
    // A colour face's `COLR` version 1, `sbix` and `SVG ` glyphs written as
    // Type 3 procedures, on every target.
    #[cfg(feature = "svg")]
    (
        "colour_glyphs",
        "749e7432242e35a68fac2b920d6db2b0e30e7665b026796db543b7a2ad90dbee",
    ),
    // A fill, a glyph, an image, a shading and a group overprinting process
    // and spot inks, rendered with overprint simulated (RC-03), on every
    // target: the composite of each paint by the overprint model and its
    // conversion to the output space.
    (
        "overprint",
        "2cc96f4128a50ffb7bf943495e6e065e7a43786ff2bf41238bbad881bcb62851",
    ),
    (
        "darkened_text",
        "3a9db32fc485aed77500d2ca861326dfac5be431c858ecc744ede80117512ece",
    ),
    (
        "hinted_text",
        "07b44f7145893c0f0cc882c9bc8d46677c11a15fee0b77c49c62cd2e97b32218",
    ),
    (
        "variable_instances",
        "c3858534fe284a4a0de7aa802afbe44abac10b2e4957f1c3ee5057e6ac47f18d",
    ),
    (
        "variable_cff2",
        "928d2c744ef517c7054aba4ce9fae0d0826513f4206fe9598b2e943bb68cf8f2",
    ),
    // Three fonts over Type 42 programs, each glyph drawn from the wrapped
    // face's `glyf` as `/FontFile2`'s is, on every target.
    (
        "type42",
        "fac5e100031f0782ba0f151c506fe29205234cbf75007788ea71ed4e79b38f09",
    ),
    (
        "metric_matched",
        "8d686ff858fe27e57167e8cc4f0179144ae848c2848c737dba36cfd022e2d709",
    ),
    (
        "edited",
        "486a18a4d46ee77140ccfab060d3cb53b03426b8cd740b154b25aea7c9fcdb7f",
    ),
    #[cfg(all(feature = "fallback-fonts", feature = "html"))]
    (
        "fallback_produced",
        "305f6be9d429ba45fca1708db1b4a069412f66ea6c0f52505fa118ae26a1cd4f",
    ),
    // With `bundled-fonts` as well, the page's font's Liberation substitute draws the
    // summation, which it has, and the lookup the four letters it lacks
    // (`substitute_glyph_by_cmap`).
    #[cfg(all(feature = "fallback-fonts", not(feature = "bundled-fonts")))]
    (
        "fallback_read",
        "3fb1d7c3243de7a1b4c9a4edaf2eb9662531ac5e1103fa77e0710776ae24ad57",
    ),
    #[cfg(all(feature = "fallback-fonts", feature = "bundled-fonts"))]
    (
        "fallback_read",
        "cc1ee7953e28523bba9964eb45f8b8e05f7e92359139b7d51765092f72060b35",
    ),
];

#[test]
fn rendering_is_stable_across_targets() {
    // A mismatch prints the replacement lines ready to paste. The length
    // check below is there because an empty table would make this test pass
    // by not looking at anything.
    assert_eq!(
        FINGERPRINTS.len(),
        GOLDEN.len(),
        "every page has a fingerprint, or the test passes by not looking"
    );

    let mut wrong = Vec::new();
    let mut inert = Vec::new();
    let defaults = RenderOptions::default();
    for fixture in GOLDEN {
        let actual = fingerprint(fixture);
        let want = FINGERPRINTS
            .iter()
            .find(|(n, _)| *n == fixture.name)
            .map(|(_, h)| *h)
            .unwrap_or_default();
        if actual != want {
            let name = fixture.name;
            wrong.push(format!("        (\"{name}\", \"{actual}\"),"));
        }
        // A page hashed with options of its own pins the path they switch
        // on only if they change its pixels; drawn with the defaults, it
        // must hash otherwise.
        let options = (fixture.options)();
        if format!("{options:?}") != format!("{defaults:?}")
            && fingerprint_with(fixture, &defaults) == actual
        {
            inert.push(fixture.name);
        }
    }

    assert!(
        wrong.is_empty(),
        "rendering does not match the committed fingerprints.\n\n\
         If two targets disagree, this is a determinism bug — find the \
         arithmetic that is not target-stable, do not update the table.\n\
         If this is a deliberate rendering change, render the page and \
         compare it with `pdfcmp` first, then paste these in:\n\n{}\n",
        wrong.join("\n")
    );
    assert!(
        inert.is_empty(),
        "these pages render the same with their own options as with the \
         defaults, so their fingerprints pin nothing the options switch on: \
         {inert:?}"
    );
}

/// **The `hinted_text` page is drawn hinted** (FT-04b.14): its fingerprint
/// pins the hinter only while the face's programs run, so the page drawn with
/// [`hinting_monochrome`] reports no warning — no `UnhintedFont`, no face this
/// build cannot draw — and differs from the same page drawn without
/// antialiasing or hinting. A face whose programs stopped reaching the
/// interpreter would draw its glyphs at their scaled points, which is as
/// stable as anything, and would become the pin.
#[test]
fn the_hinted_text_page_is_drawn_hinted() {
    let document = Document::open(hinted_text_page()).expect("it opens");
    let page = document.page(0).expect("a page");
    let hinted = page.render(&hinting_monochrome());
    assert!(hinted.warnings.is_empty(), "{:?}", hinted.warnings);
    let unhinted = page.render(&RenderOptions {
        hinting: Hinting::Off,
        ..hinting_monochrome()
    });
    assert_ne!(
        hinted.data, unhinted.data,
        "hinting moves the page's pixels"
    );
}

/// The fingerprint of `postscript_support`'s text page drawn with its glyphs'
/// own CFF and Type 1 hints ([`postscript_hinting_is_stable_across_targets`]).
const POSTSCRIPT_HINTING: &str = "ffa216260c9aed8b6f820820dffff245205c1aece6f2d0ecd0867e3b07763877";

/// The least ink the hinted text page paints: below it, the page is
/// measuring less than it claims.
const POSTSCRIPT_HINTING_INK: usize = 2000;

/// **CFF and Type 1 hint application renders alike on every target**
/// (FT-04c.8): `postscript_support`'s text page — `HImi-` in a bare CFF, an
/// `OTTO` face, a CID-keyed CFF and a Type 1 program, a line at each size
/// from 9 to 16 pixels, each origin at a phase of its own — drawn at 1x with
/// `hinting` set to the glyphs' own hints, so each glyph's stems, edge hints,
/// zones, hint-mask and replacement regions, counter group and flex are
/// fitted by `tinker_pdf_font::stem_hints` at its size and stood on the whole
/// pixel its origin rounds to, then hashed with its dimensions. The page is
/// held first to its ink floor, to report no warning, and to differ from the
/// same page drawn unhinted, so a glyph the fitter stopped reaching — drawn
/// from its em outline, as stable as anything — fails here rather than
/// becoming the pin.
#[test]
fn postscript_hinting_is_stable_across_targets() {
    let document = Document::open(postscript_support::text_page()).expect("it opens");
    let page = document.page(0).expect("a page");
    let options = RenderOptions {
        hinting: Hinting::Font,
        ..RenderOptions::default()
    };
    let hinted = page.render(&options);
    assert!(hinted.warnings.is_empty(), "{:?}", hinted.warnings);
    let drawn = ink(&hinted);
    assert!(
        drawn >= POSTSCRIPT_HINTING_INK,
        "the hinted CFF and Type 1 page painted {drawn} pixels, fewer than the \
         {POSTSCRIPT_HINTING_INK} it is supposed to: it is measuring less than \
         it claims, and its fingerprint is not evidence about anything until \
         that is fixed"
    );
    let unhinted = page.render(&RenderOptions {
        hinting: Hinting::Off,
        ..options.clone()
    });
    assert_ne!(
        hinted.data, unhinted.data,
        "hinting moves the page's pixels"
    );
    let mut input = Vec::with_capacity(hinted.data.len() + 8);
    input.extend_from_slice(&hinted.width.to_be_bytes());
    input.extend_from_slice(&hinted.height.to_be_bytes());
    input.extend_from_slice(&hinted.data);
    let hash = sha(&input);
    assert_eq!(
        hash, POSTSCRIPT_HINTING,
        "the hinted CFF and Type 1 page renders otherwise ({drawn} pixels \
         inked). If two targets disagree, this is a determinism bug -- find the \
         arithmetic that is not target-stable, do not update the pin. If the \
         fit changed deliberately, `cff_type1_hinting.rs` and the font crate's \
         `stem_hints` tests say what each glyph is now; then paste:\n\n\
         const POSTSCRIPT_HINTING: &str = \"{hash}\";\n"
    );
}

/// The fingerprint of `autohint_support`'s text page drawn with the
/// autohinter ([`autohinted_text_is_stable_across_targets`]).
const AUTOHINTED_TEXT: &str = "2519d100b74d56d8648865bd42cb0aadde8fc541e4e2d8169bfe7bbbdc3caa10";

/// The least ink the autohinted text page paints: below it, the page is
/// measuring less than it claims.
const AUTOHINTED_TEXT_INK: usize = 5000;

/// **The autohinter renders alike on every target** (FT-04d.7):
/// `autohint_support`'s text page — `Hlnoxz` in a face that carries no
/// hints, as a TrueType face, a bare CFF, an `OTTO` face, a CID-keyed CFF and
/// a Type 1 program, a line at each size from 8 to 16 pixels, each origin at
/// a phase of its own — drawn at 1x with `hinting` set to `FontOrAuto`, so
/// each face is measured from its own outlines and each glyph's stems,
/// zones, curves and the points between them are fitted by
/// `tinker_pdf_font::autohint` at its size and stood on the whole pixel its
/// origin rounds to, then hashed with its dimensions. The page is held first
/// to its ink floor, to report no warning, to measure each of its five faces
/// once, and to differ from the same page drawn unhinted, so a glyph the
/// autohinter stopped reaching — drawn from its em outline, as stable as
/// anything — fails here rather than becoming the pin.
#[test]
fn autohinted_text_is_stable_across_targets() {
    let document = Document::open(autohint_support::text_page()).expect("it opens");
    let page = document.page(0).expect("a page");
    let options = RenderOptions {
        hinting: Hinting::FontOrAuto,
        stats: true,
        ..RenderOptions::default()
    };
    let hinted = page.render(&options);
    assert!(hinted.warnings.is_empty(), "{:?}", hinted.warnings);
    assert_eq!(
        hinted.stats.map(|stats| stats.faces_analysed),
        Some(5),
        "each of the page's five faces is measured once"
    );
    let drawn = ink(&hinted);
    assert!(
        drawn >= AUTOHINTED_TEXT_INK,
        "the autohinted text page painted {drawn} pixels, fewer than the \
         {AUTOHINTED_TEXT_INK} it is supposed to: it is measuring less than it \
         claims, and its fingerprint is not evidence about anything until that \
         is fixed"
    );
    let unhinted = page.render(&RenderOptions {
        hinting: Hinting::Off,
        ..options.clone()
    });
    assert_ne!(
        hinted.data, unhinted.data,
        "the autohinter moves the page's pixels"
    );
    let mut input = Vec::with_capacity(hinted.data.len() + 8);
    input.extend_from_slice(&hinted.width.to_be_bytes());
    input.extend_from_slice(&hinted.height.to_be_bytes());
    input.extend_from_slice(&hinted.data);
    let hash = sha(&input);
    assert_eq!(
        hash, AUTOHINTED_TEXT,
        "the autohinted text page renders otherwise ({drawn} pixels inked). If \
         two targets disagree, this is a determinism bug -- find the arithmetic \
         that is not target-stable, do not update the pin. If the fit changed \
         deliberately, `autohinting.rs` and the font crate's `autohint` tests \
         say what each glyph is now; then paste:\n\n\
         const AUTOHINTED_TEXT: &str = \"{hash}\";\n"
    );
}

/// **Every fingerprint's 16-bit render tops out at its 8-bit render**
/// (RC-07.14; H-140's answer, ruling 23): every page [`GOLDEN`] holds, drawn
/// with its own options in the 16-bit format of the one they name, comes back
/// in that format and shape with each sample's top byte the byte its 8-bit
/// render holds at the same place, and that 8-bit render hashes to its
/// committed fingerprint, so what the 16-bit page tops out at is what this
/// file pins. Every shape of page the table holds is reached: text, curves,
/// shadings, patterns, groups, a mesh, JBIG2, JPEG 2000, a comic page, a fixed
/// document and a book. The 16-bit render is held to the fixture's ink floor
/// and its `UnreadableFont` check as the 8-bit one is, since a page that drew
/// nothing at sixteen bits would agree with nothing it is compared with.
#[test]
fn every_fingerprint_s_sixteen_bit_render_tops_out_at_its_eight_bit_render() {
    let mut wrong = Vec::new();
    for fixture in GOLDEN {
        let (document, at) = opened(fixture);
        let page = document.page(at).expect("a page");
        let options = (fixture.options)();
        let narrow = page.render(&options);
        let want = FINGERPRINTS
            .iter()
            .find(|(n, _)| *n == fixture.name)
            .map(|(_, h)| *h)
            .expect("every page has a fingerprint");
        let actual = hashed(fixture, &narrow);
        if actual != want {
            wrong.push(format!(
                "{}: the 8-bit render hashes {actual}, committed {want}",
                fixture.name
            ));
        }

        let format = options.format.wide();
        let wide = page.render(&RenderOptions {
            format,
            ..options.clone()
        });
        checked(fixture, &wide);
        assert_eq!(
            (wide.format, wide.width, wide.height, wide.premultiplied),
            (
                narrow.format.wide(),
                narrow.width,
                narrow.height,
                narrow.premultiplied
            ),
            "{}: the 16-bit render is the 8-bit render's format at two bytes \
             a component, and its size",
            fixture.name,
        );
        let pixel = narrow.format.pixel_bytes();
        let row = narrow.width as usize * pixel;
        let mut differing = 0usize;
        let mut first = None;
        for y in 0..narrow.height as usize {
            let bytes = &narrow.data[y * narrow.stride..][..row];
            let samples = &wide.data[y * wide.stride..][..2 * row];
            for (i, (&byte, pair)) in bytes.iter().zip(samples.chunks_exact(2)).enumerate() {
                if pair[0] != byte {
                    differing += 1;
                    first.get_or_insert((
                        i / pixel,
                        y,
                        i % pixel,
                        byte,
                        u16::from_be_bytes([pair[0], pair[1]]),
                    ));
                }
            }
        }
        if let Some((x, y, c, byte, sample)) = first {
            wrong.push(format!(
                "{}: {differing} samples whose top byte is not the 8-bit \
                 render's, the first component {c} at ({x}, {y}): {sample} \
                 against the byte {byte}",
                fixture.name
            ));
        }
    }
    assert!(
        wrong.is_empty(),
        "a 16-bit render does not top out at its 8-bit render, or that render \
         left its fingerprint (`docs/design/sixteen-bit.md`, H-140's answer):\n\n{}\n",
        wrong.join("\n")
    );
}

/// The committed fingerprint of every page in [`GOLDEN`] rendered at sixteen
/// bits a component, by name: the page drawn with its own options in the
/// 16-bit format of the one they name, hashed as [`hashed`] hashes the 8-bit
/// page — its width and height, big-endian, then its bytes, each sample two
/// of them high byte first (`docs/design/sixteen-bit.md`, "The formats and
/// their byte order"), so the order is pinned with the values.
///
/// `sixteen_bit_rendering_is_stable_across_targets` holds each page to it.
/// Each 16-bit page tops out at its 8-bit page, which [`FINGERPRINTS`] pins
/// (`every_fingerprint_s_sixteen_bit_render_tops_out_at_its_eight_bit_render`),
/// so a value here moves only with its 8-bit twin or with the low bytes the
/// design computes below it. The values were produced on
/// `x86_64-unknown-linux-gnu` and reproduced under `wasm32-wasip1`.
const FINGERPRINTS16: &[(&str, &str)] = &[
    (
        "text",
        "919e82ea71c1949ce429a8787ddc555792c14f229ca5b2c17fe74102b0f6dd4b",
    ),
    (
        "curves",
        "5333cd6576c5c7c214e413b14071ff5161dfae162c05bb6af2fab56ccb47d321",
    ),
    (
        "shading",
        "55156c091d304460c75a375bdcf4620573b98c00e7f1ff01b443705c6950dfc3",
    ),
    (
        "blend",
        "c330b11e2fb42e4c5cfca4fd430eba7ac31edbf0a2d83c20dfe2fe8eb4afd68c",
    ),
    (
        "pattern",
        "6bb8cac139e87fe5d3f0cffcb94de9d8496254a8814e51ffe7362dd8d0733a93",
    ),
    (
        "optional",
        "455c2e4a2d4898e0961c6bb61c1a61cba38fc0cd86af3296291f217d2a86467e",
    ),
    (
        "image",
        "4b19104ff4a0fe16290ee822220370b205282f4736e3e9ecc0ce5c9b47e538ab",
    ),
    (
        "transparency",
        "faa28dbfbdb8a58b775ab7a8b38ad3dcfe6ea921984c5bf01cf2e18316df3253",
    ),
    (
        "tiling",
        "ef812dd58187de93e851b55611b2be7310d58d7cd056b74f0e3cbc1d305e4559",
    ),
    (
        "jbig2",
        "5c0a823444f76d5c0a8a3bc396710d64650eecaad1c5c29068e85f488b0d281d",
    ),
    (
        "mesh",
        "d39d7667f532b4f010863c415593d2b0fe6917cf7458e78ed98c5c19a34be155",
    ),
    (
        "jpx",
        "0d35ad936127bc6c88a2fda218ed20309cc5ac1688744a5d13db41608672eedd",
    ),
    #[cfg(feature = "comics")]
    (
        "cbz",
        "d8c68eb2e6b7261409d9bb421742a4d760a1b853a3cff4972c3e0be3e6f53e5c",
    ),
    #[cfg(feature = "xps")]
    (
        "xps",
        "910eafe130e0f6c2e47766fc48d9b0194c4f298073a4989d681079fee00aaa98",
    ),
    #[cfg(all(feature = "epub", not(feature = "fallback-scripts")))]
    (
        "epub",
        "acecde31ead028b5f6c0378292e9863d5cac5cd29e7fb30dbb68747db51b58a8",
    ),
    // Where the build carries the `fallback-scripts` faces, Noto Sans draws
    // the page's NON-BREAKING HYPHEN (FT-02.5).
    #[cfg(all(feature = "epub", feature = "fallback-scripts"))]
    (
        "epub",
        "2ac3db8f52003eabda3b8242ed6e1f60e22f811c9e1dc40d4b3e6e2ec706a749",
    ),
    (
        "analytic_axial",
        "e7405e4a930ed4d4a6ae7c10bba0681b3b408f1195a6e6f5bae8ba3d83997b34",
    ),
    (
        "analytic_radial",
        "4cb7e6cbd9d2163f0c83766cf6c0d5a8c50c64737e45d9f33dc4bbd4bcb58779",
    ),
    (
        "analytic_blend",
        "5f93512eb9e7702b8de7fe1dca44ba25bc46209d806c12bb222210463af37f96",
    ),
    (
        "analytic_image",
        "50b0e941103750411ce3156bd908d9c42b4f93ab84587d1e41f4d9ad4e4016f5",
    ),
    (
        "default_spaces",
        "1211c868daa84ffa3c00f91e937cdd30c459355743c02673210c8af9b41f9e61",
    ),
    (
        "gs_text",
        "919e82ea71c1949ce429a8787ddc555792c14f229ca5b2c17fe74102b0f6dd4b",
    ),
    (
        "strokes",
        "ced914b84acc7b57d591f8b8d9b8ac66d347958451afe48a3ac64789fbddfbbe",
    ),
    (
        "bilevel",
        "5640ac3dc60e3792472b6e51b8b901e252f15ede6a4e67c339ee585dfa8fa795",
    ),
    (
        "icc",
        "208dbf80ae7c2a6443f47b7faf91841f16da7d4012ee202378ab430ec5a60367",
    ),
    (
        "jpeg_minified",
        "eac12d12cfa035c4790177354a98ae0ed4005795ebfca5f954a6efbf4d34fbf9",
    ),
    (
        "jpx_minified",
        "2381616ffecd04d5329dd1f5d1adc1c32d9de4bb788752d47d1e1357a17f1a6e",
    ),
    (
        "intents",
        "46d1d8c401f8a4dde6a511489955670024caade4606fba02c784393e8067b42d",
    ),
    #[cfg(feature = "cmap-predefined")]
    (
        "substituted_cjk",
        "2875715abcb9bf868f758c49f746c919cb1e014f85fbba6a5f5cf2ac59a609cc",
    ),
    (
        "substituted_symbols",
        "5d9068f81b7999063c5669f864935b1a7d847dad4b6279e84b0b61672621f6d0",
    ),
    (
        "multiple_master",
        "63c31c5c0a2c163e8961b70bbe8240011d06aa9c7a6208d6a0af0cab715742c2",
    ),
    #[cfg(all(feature = "epub", feature = "hyphenation"))]
    (
        "hyphenation",
        "e3cdac657ba49ed2d8f473f3fb6f75b984201388dbf1b5ab72cd3ccfe624105e",
    ),
    #[cfg(feature = "svg")]
    (
        "colour_glyphs",
        "4771cf79b8d55def9f536a7a88f4ebb128e670d0ff7b95db153d5a2a69e5a9bd",
    ),
    (
        "overprint",
        "a795739d8d303c7ccebf7fdc60d7078537d81d5bc03f2807d8ecdf58bcd2ecfb",
    ),
    (
        "darkened_text",
        "749ea1f3fdd7e8ceebb6b1d09d95df1b92432be9c5766b8ac01051c2714d2d4a",
    ),
    (
        "hinted_text",
        "948ac0df2bea9ba8f0ed084aaa78c8076d905df8a94d67993c578f40ae034b9b",
    ),
    (
        "variable_instances",
        "19ef593cbaf78da4eb0ca3b02e55dfb092587390444932ebac190358ac8f1490",
    ),
    (
        "variable_cff2",
        "f848405e5df8b11a98a3f38fa10f71c6e1ff16bbd6410fc4faa7e93ae1cc7fcd",
    ),
    (
        "type42",
        "604d3a1d366072942cc7b21d7677a6bd3e244819ba58ad2027e5dabc82b1e076",
    ),
    (
        "metric_matched",
        "1ace472a4ecf26e44413c027ebb36a7a5500811215c490b7d98b3ca55b11ec76",
    ),
    (
        "edited",
        "dafcffb20af7c2cc6972a17a7c01221a577ee31950b1d91dd90914df0865ae37",
    ),
    #[cfg(all(feature = "fallback-fonts", feature = "html"))]
    (
        "fallback_produced",
        "9e015f0b0d20ace5d350316c1421de9cda3ca000dd29035aa548f3b5af578252",
    ),
    // With `bundled-fonts` as well, the page's font's Liberation substitute draws the
    // summation, which it has, and the lookup the four letters it lacks
    // (`substitute_glyph_by_cmap`).
    #[cfg(all(feature = "fallback-fonts", not(feature = "bundled-fonts")))]
    (
        "fallback_read",
        "36dae7631b5d12da989b2a935d8ad6c1f306f57d06402089bb21df01fcedae74",
    ),
    #[cfg(all(feature = "fallback-fonts", feature = "bundled-fonts"))]
    (
        "fallback_read",
        "5c118ae9b913e52b76199e39c23daf23e8ea96291388a03840c4e08383a8aa7b",
    ),
];

/// **Rendering at sixteen bits is stable across targets** (RC-07.15): every
/// page [`GOLDEN`] holds, drawn with its own options in the 16-bit format of
/// the one they name, hashes to its committed [`FINGERPRINTS16`] value, so
/// the low bytes the design computes are the same bytes on every target, as
/// [`FINGERPRINTS`] holds the high ones. A mismatch prints the replacement
/// lines; if two targets disagree it is a determinism bug, never a table
/// edit.
#[test]
fn sixteen_bit_rendering_is_stable_across_targets() {
    assert_eq!(
        FINGERPRINTS16.len(),
        GOLDEN.len(),
        "every page has a 16-bit fingerprint, or the test passes by not looking"
    );

    let mut wrong = Vec::new();
    for fixture in GOLDEN {
        let (document, at) = opened(fixture);
        let options = (fixture.options)();
        let format = options.format.wide();
        let bitmap = document
            .page(at)
            .expect("a page")
            .render(&RenderOptions { format, ..options });
        assert_eq!(
            bitmap.format, format,
            "{}: the format asked for",
            fixture.name
        );
        let actual = hashed(fixture, &bitmap);
        let want = FINGERPRINTS16
            .iter()
            .find(|(n, _)| *n == fixture.name)
            .map(|(_, h)| *h)
            .unwrap_or_default();
        if actual != want {
            let name = fixture.name;
            wrong.push(format!(
                "    (\n        \"{name}\",\n        \"{actual}\",\n    ),"
            ));
        }
    }
    assert!(
        wrong.is_empty(),
        "rendering at sixteen bits does not match the committed fingerprints.\n\n\
         If two targets disagree, this is a determinism bug — find the \
         arithmetic that is not target-stable, do not update the table.\n\
         If this is a deliberate rendering change, paste these in:\n\n{}\n",
        wrong.join("\n")
    );
}

/// The four horizontal bands a page `height` rows tall is cut into, each as
/// its first row and its number of rows: band `i` starts at row
/// `height * i / 4`, so the bands are as even as the rows allow and none is
/// empty on any page here.
fn bands(height: u32) -> [(u32, u32); 4] {
    let edge = |i: u32| u32::try_from(u64::from(height) * u64::from(i) / 4).expect("within height");
    [0, 1, 2, 3].map(|i| (edge(i), edge(i + 1) - edge(i)))
}

/// One fingerprinted page rendered as [`bands`] through
/// [`RenderOptions::region`], the bands stacked back into one bitmap, and that
/// bitmap hashed as [`fingerprint`] hashes a page.
fn banded_fingerprint(fixture: &Fixture) -> String {
    let (document, at) = opened(fixture);
    let page = document.page(at).expect("a page");
    let options = (fixture.options)();
    let (width, height) = page.pixel_size(&options);

    let mut data = Vec::new();
    let mut warnings: Vec<RenderWarning> = Vec::new();
    let mut shape = None;
    for (top, rows) in bands(height) {
        let band = page.render(&RenderOptions {
            region: Some(PixelRegion::new(0, top, width, rows)),
            ..options.clone()
        });
        assert_eq!(
            (band.width, band.height),
            (width, rows),
            "{}: the band of {rows} rows at row {top} came back the wrong size",
            fixture.name,
        );
        let this = (band.format, band.premultiplied);
        assert_eq!(
            *shape.get_or_insert(this),
            this,
            "{}: the band at row {top} changed the pixel format",
            fixture.name,
        );
        let row = band.width as usize * band.components();
        for y in 0..band.height as usize {
            let start = y * band.stride;
            data.extend_from_slice(band.data.get(start..start + row).expect("a whole row"));
        }
        for warning in band.warnings {
            if !warnings.contains(&warning) {
                warnings.push(warning);
            }
        }
    }
    let (format, premultiplied) = shape.expect("four bands");
    let stride = data.len() / height as usize;
    hashed(
        fixture,
        &Bitmap {
            width,
            height,
            format,
            stride,
            data,
            warnings,
            premultiplied,
            stats: None,
            space: tinker_pdf::BitmapSpace::Srgb,
        },
    )
}

/// **A page drawn in four bands is the page**: every fingerprinted page
/// rendered as four horizontal bands through [`RenderOptions::region`], the
/// bands stacked in order, hashes to the page's committed fingerprint.
///
/// Ruling 5's guard, `render_regions.rs`, holds tiles to the page they come
/// from on the targets that run it; this holds the bands to the committed
/// value itself, so the same pixels come out on every target the roster's
/// tests run on, `wasm32-wasip1` among them, whichever way the page is cut.
/// It adds no hash: a band that disagrees with [`FINGERPRINTS`] is a finding
/// about the region path or about the target, never a new value.
#[test]
fn banded_rendering_reproduces_every_fingerprint() {
    let mut wrong = Vec::new();
    for fixture in GOLDEN {
        let actual = banded_fingerprint(fixture);
        let want = FINGERPRINTS
            .iter()
            .find(|(n, _)| *n == fixture.name)
            .map(|(_, h)| *h)
            .expect("every page has a fingerprint");
        if actual != want {
            wrong.push(format!(
                "{}: banded {actual}, committed {want}",
                fixture.name
            ));
        }
    }
    assert!(
        wrong.is_empty(),
        "a page drawn in four bands is not the page its fingerprint pins. \
         Ruling 5 makes a band byte-equal to its rows of the whole render, so \
         this is a finding about the region path, or, where only one target \
         disagrees, a determinism bug -- never a reason to edit the table:\n{}",
        wrong.join("\n")
    );
}

/// **The page walk and the bands are the fingerprints** (K-07's threaded
/// path, P-15): every fingerprinted page drawn on 2, 3, 4 and 7 threads —
/// named that many times in one `Document::render_pages` walk, so that many
/// workers draw it at once, and drawn in that many bands through
/// `DisplayList::render` and through `Page::render` — hashes to the page's
/// committed fingerprint, as [`fingerprint`] hashes a page.
///
/// It adds no hash: a walked or banded page that disagrees with
/// [`FINGERPRINTS`] is a finding about the pool, the bands or their merge,
/// or, where only one target disagrees, a determinism bug — never a reason to
/// edit the table. `banded_rendering_reproduces_every_fingerprint` is the
/// serial half, a caller's regions one after another; this is the threaded
/// one. On `wasm32-wasip1` no thread starts, and the walk and the bands are
/// cut, drawn and stitched on the caller, which must come to the same bytes.
#[test]
fn parallel_and_banded_renders_are_the_fingerprints() {
    use tinker_pdf::Parallelism;

    let mut wrong = Vec::new();
    let mut held = 0usize;
    for fixture in GOLDEN {
        let want = FINGERPRINTS
            .iter()
            .find(|(n, _)| *n == fixture.name)
            .map(|(_, h)| *h)
            .expect("every page has a fingerprint");
        let (document, at) = opened(fixture);
        let page = document.page(at).expect("a page");
        let list = page.display_list();
        for threads in [2usize, 3, 4, 7] {
            let options = RenderOptions {
                parallelism: Parallelism::Threads(threads),
                ..(fixture.options)()
            };
            let mut walked = Vec::new();
            document.render_pages(vec![at; threads], &options, |index, bitmap| {
                walked.push((index, bitmap));
            });
            assert_eq!(
                walked.len(),
                threads,
                "{}: every page of the walk",
                fixture.name
            );
            for (place, (index, bitmap)) in walked.iter().enumerate() {
                assert_eq!(*index, at, "{}: the page named", fixture.name);
                let bitmap = bitmap.as_ref().expect("the page renders");
                let actual = hashed(fixture, bitmap);
                if actual != want {
                    wrong.push(format!(
                        "{}: walked on {threads} threads, the walk's page {place}, {actual}",
                        fixture.name
                    ));
                }
                held += 1;
            }
            for (door, bitmap) in [
                ("DisplayList::render", list.render(&options)),
                ("Page::render", page.render(&options)),
            ] {
                let actual = hashed(fixture, &bitmap);
                if actual != want {
                    wrong.push(format!(
                        "{}: {door} in {threads} bands, {actual}",
                        fixture.name
                    ));
                }
                held += 1;
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "a page drawn on threads is not the page its fingerprint pins. The walk \
         renders each page serially on its worker and the bands are the page's \
         own regions in its one frame (ruling 5), so this is a finding about the \
         pool, the bands or their merge, or, where only one target disagrees, a \
         determinism bug -- never a reason to edit the table:\n{}",
        wrong.join("\n")
    );
    println!(
        "determinism-threads: RAN {held} walked and banded renders of {} fingerprinted \
         pages, each its committed fingerprint",
        GOLDEN.len()
    );
}

/// One fingerprinted page written as SVG with the default [`SvgOptions`], its
/// markup hashed.
///
/// The page is the one [`fingerprint`] renders, held to the same two guards
/// before it is hashed: it draws something, and nothing it draws is missing
/// for want of a face. An SVG that holds no drawing element is this format's
/// blank page, and as stable on every target as a blank render is. A third
/// guard is the format's own: a document cut off at its budget is a hash of
/// part of the page.
fn svg_fingerprint(fixture: &Fixture) -> String {
    let (document, at) = opened(fixture);
    let svg = document
        .page(at)
        .expect("a page")
        .to_svg(&SvgOptions::default());
    let drawn: usize = ["<path", "<image", "<use"]
        .iter()
        .map(|element| svg.markup.matches(element).count())
        .sum();
    assert!(
        drawn > 0,
        "the {} fixture's SVG holds no drawing element, so its hash is not \
         evidence about anything. Warnings: {:?}",
        fixture.name,
        svg.warnings,
    );
    assert!(
        !svg.warnings
            .contains(&SvgWarning::Render(RenderWarning::UnreadableFont)),
        "the {} fixture's SVG names a font this build cannot draw, so its \
         glyphs are missing from the hash",
        fixture.name,
    );
    assert!(
        !svg.warnings
            .iter()
            .any(|warning| matches!(warning, SvgWarning::Truncated { .. })),
        "the {} fixture's SVG reached its budget, so the hash is of part of \
         the page",
        fixture.name,
    );
    sha(svg.markup.as_bytes())
}

/// **`Page::to_svg` writes the same bytes on every target**: every page the
/// render fingerprints cover, written as SVG with the default [`SvgOptions`],
/// hashes to the value committed here.
///
/// What the markup is made of is arithmetic a render does not show: every
/// coordinate rounded to four places through `f64::round` and printed at its
/// shortest, each stroke's pen measured through the transform, and what the
/// writer rasterises — a mesh, a tiling pattern, a shading no gradient states
/// exactly, a soft mask read through a curve — drawn by the renderer at
/// `raster_scale` and written through the PNG encoder into a `data:` URI. Text is
/// written as the outlines of the fixtures' own faces, so one table serves the
/// default and `bundled-fonts` builds.
#[test]
fn svg_output_is_stable_across_targets() {
    // A mismatch prints the replacement lines ready to paste; the length check
    // is there because an empty table would pass by not looking.
    let expected: &[(&str, &str)] = &[
        (
            "text",
            "8cc277d52c2fa5ac801cd27120f9adbd2943f71ed5b3d69bc30b0a6e046f1a1a",
        ),
        (
            "gs_text",
            "8cc277d52c2fa5ac801cd27120f9adbd2943f71ed5b3d69bc30b0a6e046f1a1a",
        ),
        (
            "curves",
            "ca9b075cb334ca5e8dd8401d395f06f7da5af0df021c31493fa9aac497344b27",
        ),
        (
            "shading",
            "34ca88c83c577afe0f14c9b38f2b2dc9c3155a10b004889a625df8854622b07b",
        ),
        (
            "blend",
            "06aa852116a67b121d1f7ccdbde7aea0aabdf8596d19a1c9afcd8afc28c65b50",
        ),
        (
            "pattern",
            "f1ac2548406b22eedae0ecdbddc7c0dce0fab380e3f8addf6fa645f6f312e777",
        ),
        (
            "optional",
            "358782a7a63e63938294c0323e349d293a25d8c1d7303e5e099ac26aee8b8ace",
        ),
        (
            "image",
            "f3a3492d5d30bec7cb3b531e7e5241e504d55a86c6b668fe9951ac23e6e2315e",
        ),
        (
            "transparency",
            "9e7157d6451e3cbb167969507f4874927030ea866ff61201791a7d6eebd0ecd0",
        ),
        (
            "tiling",
            "b61ee3c2e2fdf8d84b62f925bce7c910f5b942e77aaa4299b3b50837bafddbde",
        ),
        (
            "jbig2",
            "53f4ce1899c7b06c31a69c19f7efe663bffd5b4eaca430d4ef9e20d41d223ad6",
        ),
        (
            "mesh",
            "77f538a2abf5ae9952ab1b2946819d7eea0713ed36c1fc196b73fc504bea8f82",
        ),
        (
            "jpx",
            "ab8df2a73b15a4b922dd286b603cadcab7c6c137f0558584817140a31c4ab1ec",
        ),
        #[cfg(feature = "comics")]
        (
            "cbz",
            "77aad756a02f1f5431828bddcb50c1cdd555a406c099fa7e1735e0981cd23e92",
        ),
        #[cfg(feature = "xps")]
        (
            "xps",
            "05f24992b8a9985791c2b2977b517f5f491353806daf7c5b3934b84c8d7c9b78",
        ),
        #[cfg(all(feature = "epub", not(feature = "fallback-scripts")))]
        (
            "epub",
            "bca8af1703074f24d393f13aed1080bf835b7083f7c7b31f5ecc616b4abf3d4e",
        ),
        // Where the build carries the `fallback-scripts` faces, Noto Sans
        // draws the page's NON-BREAKING HYPHEN (FT-02.5).
        #[cfg(all(feature = "epub", feature = "fallback-scripts"))]
        (
            "epub",
            "e1f65a5018564ef25a4ab0018f1f4022559172a8aa84ca4f41693b83b567a424",
        ),
        (
            "analytic_axial",
            "1e554b33f30b7f6ee657b6099ad1611567158a1114c3cced45d46db58fdbbe0c",
        ),
        (
            "analytic_radial",
            "1da7340a402730866089f55876f6542de0abbde845e8458692c473317fca84da",
        ),
        (
            "analytic_blend",
            "4c809ac3056a114c1d7004cac59ca93a3c4e6e925db3a82b1b2aa08fba8fa085",
        ),
        (
            "analytic_image",
            "5d845a5952a5c2bd8577dfc61e14765a8da52ae6bb921e0f3f77be096fa4d7b3",
        ),
        (
            "default_spaces",
            "ce43ce7885601b0a3a30fdf8073f2ca93ae07a3ba8a49146997b1e5f4c789f9f",
        ),
        (
            "strokes",
            "36c441354931cc517d46b3d87070e3075d3664eeb05124ecb189d126180633a9",
        ),
        (
            "bilevel",
            "17704be079071402a99457f13912c81f590ee940ff3625c311ec39ee19ac9f7f",
        ),
        (
            "icc",
            "b0fbaa803f81602b77b9d6b6a98039e831fcd6491859ab2e34295726019af97e",
        ),
        (
            "jpeg_minified",
            "bc836781ed5b97b1346e926c639891bd7d4a02dd305d63e8b7dcdc471421e5fc",
        ),
        (
            "jpx_minified",
            "29fe07b17d9f3bc9e3961e605de01343e75e2c3959957ed03305a213f3c9db82",
        ),
        (
            "intents",
            "6e94bebfee0818ed8e19b4e1055157e40ff2b29ab8fe493eb8b86b20bfa717fb",
        ),
        #[cfg(feature = "cmap-predefined")]
        (
            "substituted_cjk",
            "72288612f14f371366c41d9e7f18dcec4187625dd02a8080bf55d7b4d40116f8",
        ),
        (
            "substituted_symbols",
            "87205b73cf1cb8f36f81a283ca6ce4b0e26b2a91c916cf65574dfceecd122cd8",
        ),
        (
            "multiple_master",
            "6f82dfd1cb717371abce22d20f8917ea071f48de70f16003bcad7c2b9bacc517",
        ),
        #[cfg(all(feature = "epub", feature = "hyphenation"))]
        (
            "hyphenation",
            "debd91b21ea7c95543b9d0d79c22957eee0fdb61e6f1499e60c36491ae84c9a9",
        ),
        #[cfg(feature = "svg")]
        (
            "colour_glyphs",
            "e4e920b0078c5e27863366c98c1e2111e3c9eb241fadc9dc4478c4221d0fbe98",
        ),
        (
            "overprint",
            "4496820aee3e30e0f51ccc6da6dc8b44a38784662209e74dfb4e23d6aec3ef50",
        ),
        (
            "darkened_text",
            "8cc277d52c2fa5ac801cd27120f9adbd2943f71ed5b3d69bc30b0a6e046f1a1a",
        ),
        (
            "hinted_text",
            "b36e674132d1384f9772c1377414f25d913976d7ab49f6db9fab38290a58e9ba",
        ),
        (
            "variable_instances",
            "abf012877ccf17f601384ca39e3b575a1e4c0d3a30dc8a19490232e742c462ef",
        ),
        (
            "variable_cff2",
            "85d0b06c87e4c90e3a8e95fa9608b76e20e1825f9ee53194f6c442fa19a228b8",
        ),
        (
            "type42",
            "b40b8925258dad645bba41a82f3dbc4a93ba14bd483bd268d6f17349ee5dbd05",
        ),
        (
            "metric_matched",
            "d9e135bbe9644cbd6504188bdb65a7c22ba079a5d20dc2197748adb8be29ca6c",
        ),
        (
            "edited",
            "86be79633ae045b0442cbf18103c2e9e3c5e4a3f61e0456e8cc0646e92b63947",
        ),
        #[cfg(all(feature = "fallback-fonts", feature = "html"))]
        (
            "fallback_produced",
            "0f61514a935c42f47cb15493f7ae0311daaf30028ab880d76b24b9e7fe6c036c",
        ),
        // With `bundled-fonts` as well, the page's font's Liberation substitute draws the
        // summation, which it has, and the lookup the four letters it lacks
        // (`substitute_glyph_by_cmap`).
        #[cfg(all(feature = "fallback-fonts", not(feature = "bundled-fonts")))]
        (
            "fallback_read",
            "9e8d0c948d2e180c4e81b70d28529d239ec22e2aac4ff02d29ffc18cb050d7b6",
        ),
        #[cfg(all(feature = "fallback-fonts", feature = "bundled-fonts"))]
        (
            "fallback_read",
            "409f459ddd47bfd228d9bb4a6eb42b4efcf143b9054d544966586a7bfcd27b5b",
        ),
    ];
    assert_eq!(
        expected.len(),
        GOLDEN.len(),
        "every page has an SVG hash, or the test passes by not looking"
    );

    let mut wrong = Vec::new();
    for fixture in GOLDEN {
        let actual = svg_fingerprint(fixture);
        let want = expected
            .iter()
            .find(|(n, _)| *n == fixture.name)
            .map(|(_, h)| *h)
            .unwrap_or_default();
        if actual != want {
            let name = fixture.name;
            wrong.push(format!("        (\"{name}\", \"{actual}\"),"));
        }
    }

    assert!(
        wrong.is_empty(),
        "the SVG output does not match the committed hashes.\n\n\
         If two targets disagree, this is a determinism bug — find the \
         arithmetic that is not target-stable, do not update the table.\n\
         If the SVG writer or the renderer changed deliberately, write the \
         page out with `Page::to_svg` and read the difference first, then \
         paste these in:\n\n{}\n",
        wrong.join("\n")
    );
}

/// The engine's own sRGB ICC profile, `tinker_pdf::SRGB_PROFILE`, hashed
/// (`docs/design/icc.md`, RC-19).
///
/// The profile is computed when the engine is built, by
/// `crates/tinker-pdf-color/build.rs` from IEC 61966-2-1's published
/// numbers, and a build script runs on the build host whatever the target:
/// so this is ruling 4 held over the build host's arithmetic as well as the
/// target's. The script's four IEEE operations and `tinker_pdf_math::pow`
/// make one answer on every host, and this pin is what says so on each
/// target the suite runs on. **A hash that differs between build hosts is a
/// determinism bug in `build.rs`, never a table edit.**
///
/// The hash covers every byte — the colorants and the curve, and as much the
/// header's date and the `desc` and `cprt` texts — so a one-byte change to
/// the description is another profile, and the second half of the test
/// shows the pin sees one.
#[test]
fn the_first_party_srgb_profile_is_one_byte_string_on_every_target() {
    let profile = tinker_pdf::SRGB_PROFILE;
    // The profile this hash is about, asserted rather than assumed: an ICC
    // profile of a display, RGB into XYZ, of the size RC-19.1's layout gives.
    assert_eq!(&profile[36..40], b"acsp", "an ICC profile");
    assert_eq!(&profile[12..24], b"mntrRGB XYZ ", "a display, RGB into XYZ");
    assert_eq!(profile.len(), 2624, "RC-19.1's layout");
    assert_eq!(
        sha(profile),
        "25219b24748844890523c69184ba4f4f010edba7c692be2166b57e8aa3e863cd",
        "the first-party sRGB profile is not the bytes it was. If two targets \
         or two build hosts disagree, this is a determinism bug in \
         `crates/tinker-pdf-color/build.rs` -- find the arithmetic that is not \
         host-stable, do not update the pin. If the profile changed \
         deliberately, `crates/tinker-pdf-color/tests/srgb_profile.rs` says \
         what it holds now. The profile is {} bytes.",
        profile.len()
    );

    let description = b"sRGB IEC 61966-2-1 (tinker-pdf)";
    let at = profile
        .windows(description.len())
        .position(|window| window == description)
        .expect("the description is in the profile");
    let mut changed = profile.to_vec();
    changed[at] ^= 0x01;
    assert_ne!(
        sha(&changed),
        sha(profile),
        "one byte of `desc` is another profile"
    );
}

// ---- the ICC transforms (RC-20) --------------------------------------------

/// What a set of fingerprinted transforms answered, as the bytes its
/// fingerprint hashes: each section named and ended by a NUL, then its
/// answers, every number big-endian.
#[derive(Default)]
struct Answers(Vec<u8>);

impl Answers {
    /// A section's name, or any other text, ended by a NUL.
    fn text(&mut self, text: &str) {
        self.0.extend_from_slice(text.as_bytes());
        self.0.push(0);
    }

    /// A count.
    fn count(&mut self, value: usize) {
        self.0.extend_from_slice(&(value as u64).to_be_bytes());
    }

    /// Sixteen-bit values: device channels, or sRGB at sixteen bits.
    fn words(&mut self, values: &[u16]) {
        for value in values {
            self.0.extend_from_slice(&value.to_be_bytes());
        }
    }

    /// Real numbers, by their bits.
    fn reals(&mut self, values: &[f64]) {
        for value in values {
            self.0.extend_from_slice(&value.to_bits().to_be_bytes());
        }
    }

    /// The SHA-256 of everything recorded, in hex.
    fn fingerprint(&self) -> String {
        sha(&self.0)
    }
}

/// The device components a transform into the connection space is
/// fingerprinted at: each of `channels` axes stepped evenly from 0 to 1 — in
/// fortieths for one channel, in tenths for two or three, in sixths for
/// four or more — the first axis slowest. Most of them fall between a grid's
/// nodes, so a grid's interpolation is in the answers beside its nodes.
fn device_grid(channels: usize) -> Vec<Vec<f64>> {
    let steps = match channels {
        1 => 40,
        2 | 3 => 10,
        _ => 6,
    };
    let points = steps + 1;
    let count = (0..channels).fold(1usize, |count, _| count * points);
    (0..count)
        .map(|index| {
            let mut rest = index;
            let mut components = vec![0.0; channels];
            for slot in components.iter_mut().rev() {
                *slot = (rest % points) as f64 / steps as f64;
                rest /= points;
            }
            components
        })
        .collect()
}

/// The connection-space values a transform out of it is fingerprinted at,
/// in the profile's own connection space: under Lab, `L*` from 0 to 100 in
/// eighths and `a*` and `b*` from −128 to 128 in steps of 32; under XYZ,
/// each of `X`, `Y` and `Z` from 0 to 1.25 in steps of 5/32, past the PCS
/// white. Lab's first point, `L*` 0 and `a*` and `b*` −128, is the corner a
/// table's first grid node stands at.
fn connection_grid(lab: bool) -> Vec<[f64; 3]> {
    let axis = |lightness: bool, step: usize| {
        let step = step as f64;
        match (lab, lightness) {
            (true, true) => 12.5 * step,
            (true, false) => -128.0 + 32.0 * step,
            (false, _) => 0.156_25 * step,
        }
    };
    let mut grid = Vec::with_capacity(9 * 9 * 9);
    for first in 0..9 {
        for second in 0..9 {
            for third in 0..9 {
                grid.push([axis(true, first), axis(false, second), axis(false, third)]);
            }
        }
    }
    grid
}

/// `bytes` parsed, or a panic naming the profile: a fingerprint of a profile
/// the parser refused would be a fingerprint of the refusal.
fn parsed(name: &str, bytes: &[u8]) -> Profile {
    Profile::parse(bytes)
        .unwrap_or_else(|error| panic!("the {name} profile does not parse: {error:?}"))
}

/// Each intent's transform of `profile` into sRGB, at sixteen bits a
/// channel, at every point of [`device_grid`].
fn forward_answers(answers: &mut Answers, name: &str, profile: &Profile) {
    let channels = profile.channels().map_or(0, usize::from);
    assert!(
        channels > 0,
        "the {name} profile's data space has a channel count"
    );
    let grid = device_grid(channels);
    for intent in Intent::ALL {
        let transform = Transform::compile(profile, intent)
            .unwrap_or_else(|| panic!("the {name} profile has no {intent:?} transform"));
        answers.text(&format!("{name} into sRGB, {intent:?}"));
        for components in &grid {
            answers.words(&transform.apply16(components));
        }
    }
}

/// Each intent's transform of `profile` out of the connection space
/// (`icc::Output`) at every point of [`connection_grid`]: how many device
/// channels it gives, and each value's.
fn output_answers(answers: &mut Answers, name: &str, profile: &Profile) {
    let grid = connection_grid(&profile.pcs == b"Lab ");
    for intent in Intent::ALL {
        let output = Output::compile(profile, intent).unwrap_or_else(|error| {
            panic!("the {name} profile has no {intent:?} transform out of the connection space: {error:?}")
        });
        answers.text(&format!("{name} out of the connection space, {intent:?}"));
        answers.count(output.channels());
        for &pcs in &grid {
            answers.words(output.apply(pcs).channels());
        }
    }
}

/// Each intent's answer from `profile`'s gamut tag at every point of
/// [`connection_grid`]: in, out, or none. The tag is held to answering both
/// ways over the grid, so the fingerprint is of its table and not of its
/// absence.
fn gamut_answers(answers: &mut Answers, name: &str, profile: &Profile) {
    let grid = connection_grid(&profile.pcs == b"Lab ");
    for intent in Intent::ALL {
        let output = Output::compile(profile, intent).unwrap_or_else(|error| {
            panic!("the {name} profile has no {intent:?} transform out of the connection space: {error:?}")
        });
        let verdicts: Vec<Option<bool>> = grid.iter().map(|&pcs| output.in_gamut(pcs)).collect();
        let inside = verdicts.iter().filter(|&&v| v == Some(true)).count();
        let outside = verdicts.iter().filter(|&&v| v == Some(false)).count();
        assert!(
            inside > 0 && outside > 0,
            "the {name} profile's gamut tag answers {inside} in and {outside} out of \
             {} under {intent:?}, where its table has corners of both",
            verdicts.len()
        );
        answers.text(&format!("{name} in gamut, {intent:?}"));
        for verdict in verdicts {
            answers.0.push(match verdict {
                None => 0,
                Some(true) => 1,
                Some(false) => 2,
            });
        }
    }
}

/// Every colour `profile`'s `ncl2` names (`icc::NamedColours`): the tag's
/// prefix, suffix, vendor flag and device-coordinate count, then each
/// colour's name, connection-space coordinates, device coordinates and sRGB
/// at sixteen bits.
fn named_answers(answers: &mut Answers, name: &str, profile: &Profile) {
    let named = profile
        .named
        .as_ref()
        .unwrap_or_else(|| panic!("the {name} profile names no colours"));
    assert!(!named.is_empty(), "the {name} profile names no colours");
    answers.text(&format!("{name} named colours"));
    answers.text(named.prefix());
    answers.text(named.suffix());
    answers.0.extend_from_slice(&named.vendor().to_be_bytes());
    answers.count(named.device_channels());
    for colour in named.iter() {
        answers.text(colour.name());
        answers.reals(&colour.pcs());
        answers.0.push(u8::from(colour.lab()));
        answers.words(colour.device());
        answers.words(&colour.to_rgb16());
    }
}

/// `profile`'s device link (`icc::Link`) at every point of [`device_grid`]
/// over its inputs: the space it gives, its channel counts, and each colour's
/// device values.
fn link_answers(answers: &mut Answers, name: &str, profile: &Profile) {
    let link = Link::compile(profile)
        .unwrap_or_else(|error| panic!("the {name} profile is no device link: {error:?}"));
    answers.text(&format!("{name} linked"));
    answers.0.extend_from_slice(&link.output_space());
    answers.count(link.inputs());
    answers.count(link.channels());
    for components in device_grid(link.inputs()) {
        answers.words(link.apply(&components).channels());
    }
}

/// The models inverted (`transforms::model_profiles`), with the transforms
/// into sRGB they invert.
fn models_answers() -> Answers {
    let mut answers = Answers::default();
    for (index, bytes) in transforms::model_profiles().iter().enumerate() {
        let name = format!("model {index}");
        let profile = parsed(&name, bytes);
        forward_answers(&mut answers, &name, &profile);
        output_answers(&mut answers, &name, &profile);
    }
    answers
}

/// The version 2 tables both ways (`transforms::lut_profiles`), `bump` added
/// to the first entry of one `B2A0` grid.
fn lut_answers(bump: u16) -> Answers {
    let mut answers = Answers::default();
    for (index, bytes) in transforms::lut_profiles(bump).iter().enumerate() {
        let name = format!("lut {index}");
        let profile = parsed(&name, bytes);
        forward_answers(&mut answers, &name, &profile);
        output_answers(&mut answers, &name, &profile);
    }
    answers
}

/// Version 4's `mAB ` in and `mBA ` out (`transforms::mba_profile`).
fn mba_answers() -> Answers {
    let mut answers = Answers::default();
    let profile = parsed("mba", &transforms::mba_profile());
    forward_answers(&mut answers, "mba", &profile);
    output_answers(&mut answers, "mba", &profile);
    answers
}

/// The device links (`transforms::link_profiles`).
fn links_answers() -> Answers {
    let mut answers = Answers::default();
    for (index, bytes) in transforms::link_profiles().iter().enumerate() {
        let name = format!("link {index}");
        link_answers(&mut answers, &name, &parsed(&name, bytes));
    }
    answers
}

/// The gamut tag (`transforms::gamut_profile`).
fn gamut_tag_answers() -> Answers {
    let mut answers = Answers::default();
    let profile = parsed("gamut", &transforms::gamut_profile());
    gamut_answers(&mut answers, "gamut", &profile);
    answers
}

/// The named colours (`transforms::named_profiles`).
fn named_colour_answers() -> Answers {
    let mut answers = Answers::default();
    for (index, bytes) in transforms::named_profiles().iter().enumerate() {
        let name = format!("named {index}");
        named_answers(&mut answers, &name, &parsed(&name, bytes));
    }
    answers
}

/// Multi-process elements both ways: a model's `D2B0` and `B2D0` beside it
/// (`transforms::elements_beside_a_model_profile`), and a version 5
/// profile's `A2B0` and `B2A0` (`transforms::v5_elements_profile`).
fn multi_process_answers() -> Answers {
    let mut answers = Answers::default();
    for (name, bytes) in [
        (
            "beside a model",
            transforms::elements_beside_a_model_profile(),
        ),
        ("version 5", transforms::v5_elements_profile()),
    ] {
        let profile = parsed(name, &bytes);
        forward_answers(&mut answers, name, &profile);
        output_answers(&mut answers, name, &profile);
    }
    answers
}

/// The calculator both ways (`transforms::calculator_profile`).
fn calculator_answers() -> Answers {
    let mut answers = Answers::default();
    let profile = parsed("calculator", &transforms::calculator_profile());
    forward_answers(&mut answers, "calculator", &profile);
    output_answers(&mut answers, "calculator", &profile);
    answers
}

/// The spectral connection space both ways (`transforms::spectral_profile`):
/// spectra reduced against the profile's own observer on the way in, and its
/// viewing conditions connected through its `s2cp` on the way out.
fn spectral_answers() -> Answers {
    let mut answers = Answers::default();
    let profile = parsed("spectral", &transforms::spectral_profile());
    forward_answers(&mut answers, "spectral", &profile);
    output_answers(&mut answers, "spectral", &profile);
    answers
}

/// Each set of transforms [`icc_transforms_are_stable_across_targets`]
/// fingerprints, by name, with what it answered.
fn icc_transform_sets() -> Vec<(&'static str, Answers)> {
    vec![
        ("output_models", models_answers()),
        ("output_lut", lut_answers(0)),
        ("output_mba", mba_answers()),
        ("link", links_answers()),
        ("gamut", gamut_tag_answers()),
        ("named", named_colour_answers()),
        ("multi_process", multi_process_answers()),
        ("calculator", calculator_answers()),
        ("spectral", spectral_answers()),
    ]
}

/// The committed fingerprint of each set of [`icc_transform_sets`], by name
/// (RC-20.14).
///
/// Each value is a run's output, recorded from `cargo test` on the first
/// target it runs on, which prints the lines to paste, and held there on
/// every other; a value two targets disagree on is a determinism bug, never a
/// table edit.
const ICC_TRANSFORMS: &[(&str, &str)] = &[
    // A matrix/TRC profile's three curve types inverted, and a grey
    // profile's under XYZ and under Lab, each intent's way in and out.
    (
        "output_models",
        "fbaaeadad871a3454d61b80787789868a9d8476dc7067e8e3cf148818829a763",
    ),
    // `mft2` and `mft1` out of Lab, one table an intent, and `mft2` out of
    // XYZ through its matrix.
    (
        "output_lut",
        "f3b8f94ee1b2a07bbc35e91fc674f8d64ca3d6bccb43db6b6e2cbba7c3081a02",
    ),
    // An `mAB ` in and an `mBA ` of all five stages out.
    (
        "output_mba",
        "b2d96902257efefb3311a6d28e458359ba8ada5288a76bb8c6e12d6db95121ec",
    ),
    // A link through its `D2B0`, and one through its `A2B0`.
    (
        "link",
        "91bcde4830dadd693b23b50c36ae9dfecb5d40af2ced1e3ee170043ab56e750d",
    ),
    // A gamut tag's in and out under each intent.
    (
        "gamut",
        "d187cb485ec1f4597011404120c1fa77022c26b6a944aa79cefbad9efb33f448",
    ),
    // Named colours over Lab and over XYZ.
    (
        "named",
        "5526c4037291061447338bffa798dc4d9b13bb3e953831626251863652b98f28",
    ),
    // `D2B0` and `B2D0` beside a model, and a version 5 profile's elements
    // both ways.
    (
        "multi_process",
        "04c1689eeeebcb8fdb3e0f547bb1516d06fe0345d49b56a82d797db9d6714314",
    ),
    // A calculator element in, sampled calculator curves out.
    (
        "calculator",
        "178047f794a22840970fd2a7643e07baea57f71f4ee0da70ff8dda48f000e012",
    ),
    // Reflectance spectra reduced in, and the viewing conditions connected
    // both ways.
    (
        "spectral",
        "930a717374fc66e10cd97cb13d680d0d3d9c6a3b8ea352aba2d939894b0588d9",
    ),
];

/// **Every transform RC-20 reads answers the same on every target**: the
/// way out of the connection space through a model inverted, through
/// `mft1`, `mft2` and `mBA ` tables and through multi-process elements; a
/// device link; a gamut tag; named colours; and version 5's elements, its
/// calculator and its spectral connection space — each set's every answer
/// over a fixed grid of inputs, under every intent, hashed
/// (`docs/features/determinism.md`). The profiles are built in
/// `icc_support/transforms.rs` from sums and products alone, so they are the
/// same bytes on every target. `tinker-pdf-color` has no edge to a hash, so
/// the hashing is this file's, as its other fingerprints are.
///
/// The second half shows the hash sees one level: one entry of one compiled
/// table — the first node of an `mft2` `B2A0` grid — raised by one, the
/// device value at that node is one higher and the set's hash is another.
#[test]
fn icc_transforms_are_stable_across_targets() {
    let corner = [0.0, -128.0, -128.0];
    let first_entry = |bump: u16| {
        let profile = parsed("lut", &transforms::lut_profiles(bump)[0]);
        Output::compile(&profile, Intent::Perceptual)
            .expect("perceptual converts out of the connection space through B2A0")
            .apply(corner)
            .channels()[0]
    };
    assert_eq!(
        first_entry(1),
        first_entry(0) + 1,
        "the device value at the B2A0 grid's first node is that node's entry"
    );

    let sets = icc_transform_sets();
    let lut = sets
        .iter()
        .find(|(name, _)| *name == "output_lut")
        .map(|(_, answers)| answers.fingerprint())
        .expect("the tables are fingerprinted");
    assert_ne!(
        lut_answers(1).fingerprint(),
        lut,
        "one level of one table entry is another fingerprint"
    );

    assert_eq!(
        sets.iter().map(|(name, _)| *name).collect::<Vec<_>>(),
        ICC_TRANSFORMS
            .iter()
            .map(|(name, _)| *name)
            .collect::<Vec<_>>(),
        "every set has a fingerprint, or the test passes by not looking"
    );
    let mut wrong = Vec::new();
    for (name, answers) in &sets {
        let actual = answers.fingerprint();
        let want = ICC_TRANSFORMS
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, hash)| *hash)
            .unwrap_or_default();
        if actual != want {
            wrong.push(format!("    (\"{name}\", \"{actual}\"),"));
        }
    }
    assert!(
        wrong.is_empty(),
        "the ICC transforms do not answer what their committed fingerprints \
         say.\n\nIf two targets disagree, this is a determinism bug — find the \
         arithmetic that is not target-stable, do not update the table.\n\
         If a transform changed deliberately, read what moved first, then \
         paste these in:\n\n{}\n",
        wrong.join("\n")
    );
}

/// **Three pictures through version 5 profiles** (ICC.2), on one 120 x 40
/// page: 4 x 4 RGB samples in each of the spaces `spaces` names, side by
/// side, each sample ten pixels square at whole-pixel offsets and magnified
/// without `/Interpolate`, so every pixel is one sample's converted colour.
/// Objects 8, 9 and 10 are [`transforms::v5_elements_profile`],
/// [`transforms::calculator_profile`] and [`transforms::spectral_profile`],
/// which the spaces may name or not.
fn v5_page_in(spaces: [&str; 3]) -> Vec<u8> {
    let content = "q 40 0 0 40 0 0 cm /Im0 Do Q\n\
                   q 40 0 0 40 40 0 cm /Im1 Do Q\n\
                   q 40 0 0 40 80 0 cm /Im2 Do Q";
    // Each picture's sixteen samples stepped through the byte range at three
    // rates, starting at its own place, so no two pictures and no two
    // samples are one colour, and none is white.
    let image = |picture: u32, space: &str| {
        let samples: Vec<u8> = (0..16u32)
            .flat_map(|i| {
                let i = i + 7 * picture;
                [(i * 61) % 256, (i * 29 + 90) % 256, (i * 113 + 30) % 256]
            })
            .map(|value| value as u8)
            .collect();
        let samples = hex(&samples);
        format!(
            "<< /Type /XObject /Subtype /Image /Width 4 /Height 4\n\
   /ColorSpace {space} /BitsPerComponent 8 /Filter /ASCIIHexDecode\n\
   /Length {} >>\nstream\n{samples}\nendstream",
            samples.len()
        )
    };
    let mut bytes = format!(
        "%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 120 40]\n\
   /Resources << /XObject << /Im0 5 0 R /Im1 6 0 R /Im2 7 0 R >> >>\n\
   /Contents 4 0 R >>\nendobj\n\
4 0 obj\n<< /Length {} >>\nstream\n{content}\nendstream\nendobj\n\
5 0 obj\n{}\nendobj\n\
6 0 obj\n{}\nendobj\n\
7 0 obj\n{}\nendobj\n",
        content.len(),
        image(0, spaces[0]),
        image(1, spaces[1]),
        image(2, spaces[2]),
    )
    .into_bytes();
    for (number, profile) in [
        (8, transforms::v5_elements_profile()),
        (9, transforms::calculator_profile()),
        (10, transforms::spectral_profile()),
    ] {
        bytes.extend_from_slice(
            format!(
                "{number} 0 obj\n<< /N 3 /Length {} >>\nstream\n",
                profile.len()
            )
            .as_bytes(),
        );
        bytes.extend_from_slice(&profile);
        bytes.extend_from_slice(b"\nendstream\nendobj\n");
    }
    bytes.extend_from_slice(b"trailer\n<< /Size 11 /Root 1 0 R >>\n%%EOF\n");
    bytes
}

/// The version 5 page: [`v5_page_in`] through the multi-process, the
/// calculator and the spectral profile, one a picture.
fn v5_page() -> Vec<u8> {
    v5_page_in([
        "[/ICCBased 8 0 R]",
        "[/ICCBased 9 0 R]",
        "[/ICCBased 10 0 R]",
    ])
}

/// The committed fingerprint of [`v5_page`], rendered at the default
/// options, as [`hashed`] hashes a page (RC-20.14).
///
/// A run's output, recorded from `cargo test` on the first target it runs
/// on, which prints the value to paste, and held there on every other.
const V5_PAGE: &str = "a333609d7530ff120e924b265444ba59e3453ed488e103c28e944d29cbb24da9";

/// **A page drawn through version 5 profiles renders the same on every
/// target** (RC-20.14): [`v5_page`]'s three pictures, each through its own
/// profile's `A2B0` or `D2B0` — multi-process elements, a calculator, spectra
/// reduced against the profile's observer — read through the transform's
/// grid on the image's row path, hashed as a page is.
///
/// Each picture is first held to differ from the same samples drawn as
/// `/DeviceRGB`, which is how a picture whose profile the parser refused
/// would draw: a page converting through its component count alone would be
/// stable too, and its fingerprint would say nothing about version 5.
#[test]
fn a_v5_profiled_page_renders_the_same_on_every_target() {
    let fixture = Fixture {
        name: "v5",
        build: v5_page,
        open: Open::Closed,
        options: RenderOptions::default,
        // Every one of the page's 4 800 pixels is painted, none white.
        least_ink: 2_400,
    };
    let (document, at) = opened(&fixture);
    let options = RenderOptions::default();
    let bitmap = document.page(at).expect("a page").render(&options);
    let twin = Document::open(v5_page_in(["/DeviceRGB"; 3]))
        .expect("it opens")
        .page(0)
        .expect("a page")
        .render(&options);
    assert_eq!(
        (bitmap.width, bitmap.height, bitmap.stride),
        (twin.width, twin.height, twin.stride),
        "the page and its twin are one size"
    );
    let components = bitmap.components();
    let width = bitmap.width as usize;
    for (picture, what) in ["multi-process", "calculator", "spectral"]
        .into_iter()
        .enumerate()
    {
        let columns = width * picture / 3..width * (picture + 1) / 3;
        let differs = (0..bitmap.height as usize).any(|row| {
            columns.clone().any(|column| {
                let at = row * bitmap.stride + column * components;
                bitmap.data[at..at + components] != twin.data[at..at + components]
            })
        });
        assert!(
            differs,
            "the {what} picture draws as /DeviceRGB does, which is how a picture \
             whose profile the parser refused would draw"
        );
    }
    let actual = hashed(&fixture, &bitmap);
    assert_eq!(
        actual, V5_PAGE,
        "the version 5 page does not render to its committed fingerprint. If \
         two targets disagree, this is a determinism bug; if this is a \
         deliberate rendering change, compare the page first, then paste:\n\n\
         const V5_PAGE: &str = \"{actual}\";\n"
    );
}

/// The committed hash of every answer the font measurement API gives over
/// [`measured_face`], as [`font_measurements`] writes them (FT-16.5).
///
/// A run's output, recorded from `cargo test` on the first target it runs
/// on, which prints the value to paste, and held there on every other.
const FONT_MEASUREMENTS: &str = "34a4b74d26b584b78b4fca8ae985bb23f958b88e2aaa9650a2383cad5cf92164";

/// The sizes the measurement fingerprint asks each `_at` answer and each
/// text's length at: fractions, three of them with no exact binary form.
const MEASURED_SIZES: [f64; 5] = [0.75, 9.5, 10.3, 11.7, 1.0 / 3.0];

/// The texts whose lengths the measurement fingerprint asks: Latin with and
/// without the accents and punctuation outside ASCII, the face's Greek and
/// Cyrillic, and characters the face has no glyph for, which take its
/// `.notdef`.
const MEASURED_TEXTS: [&str; 4] = [
    "Sphinx of black quartz, judge my vow.",
    "Ångström’s façade — naïve “quotes”, fiancée, œuvre",
    "Ελληνικά и кириллица",
    "\u{E000}\u{10FFFF}\u{1F600} past the face",
];

/// The face the measurement fingerprint measures: a committed Liberation
/// face, included by bytes as this file includes its other inputs, so the
/// test reads no file system on any target.
fn measured_face() -> Vec<u8> {
    include_bytes!("../../tinker-pdf-font/data/liberation/LiberationSerif-Italic.ttf").to_vec()
}

/// Every answer `metrics` gives, in one order, each number as its IEEE bits
/// and each absent answer a zero byte: the font's format, glyph count, units
/// per em, flags and box; each glyph's advance and box in font units and at
/// [`MEASURED_SIZES`], its name and the glyph the name answers; every code
/// point and its glyph; and each of [`MEASURED_TEXTS`]' lengths at each size.
fn font_measurements(metrics: &tinker_pdf::FontMetrics) -> Vec<u8> {
    fn number(out: &mut Vec<u8>, value: Option<f64>) {
        match value {
            Some(value) => {
                out.push(1);
                out.extend_from_slice(&value.to_bits().to_le_bytes());
            }
            None => out.push(0),
        }
    }
    fn rect(out: &mut Vec<u8>, value: Option<tinker_pdf::Rect>) {
        match value {
            Some(rect) => {
                out.push(1);
                for edge in [rect.x0, rect.y0, rect.x1, rect.y1] {
                    out.extend_from_slice(&edge.to_bits().to_le_bytes());
                }
            }
            None => out.push(0),
        }
    }
    fn glyph(out: &mut Vec<u8>, value: Option<u16>) {
        out.extend_from_slice(&value.map_or(u32::MAX, u32::from).to_le_bytes());
    }

    let mut out = Vec::new();
    out.extend_from_slice(format!("{:?}", metrics.format()).as_bytes());
    out.extend_from_slice(&metrics.glyph_count().to_le_bytes());
    number(&mut out, Some(metrics.units_per_em()));
    out.extend_from_slice(&metrics.flags().bits().to_le_bytes());
    rect(&mut out, metrics.font_box());
    for size in MEASURED_SIZES {
        rect(&mut out, metrics.font_box_at(size));
    }
    for id in 0..metrics.glyph_count() {
        number(&mut out, metrics.advance(id));
        rect(&mut out, metrics.glyph_box(id));
        for size in MEASURED_SIZES {
            number(&mut out, metrics.advance_at(id, size));
            rect(&mut out, metrics.glyph_box_at(id, size));
        }
        let name = metrics.glyph_name(id);
        match name {
            Some(name) => {
                out.extend_from_slice(&(name.len() as u32).to_le_bytes());
                out.extend_from_slice(name.as_bytes());
            }
            None => out.extend_from_slice(&u32::MAX.to_le_bytes()),
        }
        glyph(&mut out, name.and_then(|name| metrics.glyph_for_name(name)));
    }
    let points = metrics.code_points();
    out.extend_from_slice(&(points.len() as u32).to_le_bytes());
    for c in points {
        out.extend_from_slice(&u32::from(c).to_le_bytes());
        glyph(&mut out, metrics.glyph_for_char(c));
    }
    for text in MEASURED_TEXTS {
        for size in MEASURED_SIZES {
            number(&mut out, Some(metrics.text_length(text, size)));
        }
    }
    out
}

/// **The font measurement API answers alike on every target** (FT-16.5).
///
/// Every answer over [`measured_face`], written by [`font_measurements`] and
/// hashed: each glyph's advance, box and name both ways, in font units and
/// at fractional sizes, the font's box, units and flags, every code point and
/// its glyph, and text lengths at fractional sizes. Each number enters as its
/// IEEE bits, so a last-place difference between targets is another hash.
/// The answers are also the same bytes asked of a clone, which shares what
/// was read, and of a second reading of the face whose last block is read
/// first.
#[test]
fn font_measurements_are_stable_across_targets() {
    let metrics =
        tinker_pdf::FontMetrics::from_bytes(measured_face()).expect("the committed face measures");
    // The face this hash is about, asserted rather than assumed: a TrueType
    // italic of more glyphs than one block reads.
    assert_eq!(metrics.format(), tinker_pdf::FontFormat::TrueType);
    assert!(metrics.flags().contains(tinker_pdf::FontFlags::ITALIC));
    assert!(metrics.glyph_count() > 256, "more glyphs than one block");

    let answers = font_measurements(&metrics);
    assert_eq!(
        font_measurements(&metrics.clone()),
        answers,
        "a clone answers as the measurement it was cloned from"
    );
    let again =
        tinker_pdf::FontMetrics::from_bytes(measured_face()).expect("the committed face measures");
    let last = again.glyph_count() - 1;
    assert_eq!(again.glyph_box(last), metrics.glyph_box(last));
    assert_eq!(
        font_measurements(&again),
        answers,
        "the order the blocks are read in changes no answer"
    );

    let hash = sha(&answers);
    assert_eq!(
        hash, FONT_MEASUREMENTS,
        "the font measurement API's answers over LiberationSerif-Italic.ttf are \
         not what they were. If two targets disagree, this is a determinism \
         bug -- find the arithmetic that is not target-stable, do not update \
         the pin. If an answer changed deliberately, `tests/font_metrics.rs` \
         holds what each answer is now; then paste:\n\n\
         const FONT_MEASUREMENTS: &str = \"{hash}\";\n"
    );
}

/// The bytes the CBZ synthesiser hands `CosDocument::open`, hashed.
///
/// *Added August 2026, with gap 29 milestone 6.* The `cbz` fingerprint above
/// covers the synthesis only as far as the synthesis reaches pixels, and that
/// is less far than it looks: **object numbering, dictionary key order and
/// stream framing are invisible to it**, because a document renumbered or
/// re-keyed parses to the same page tree and draws the same picture. Ruling 4
/// is a claim about rendering, and this is the one place in this repository
/// where a *written* document is an input to it — so the written bytes get a
/// claim of their own.
///
/// It also covers three things no rendered hash can:
///
/// - **the writer's deflate encoder.** The decoded route re-compresses its own
///   samples in `png_embed`, so `zlib_compress`'s output is in these bytes.
///   Every other fixture in this file renders a document that was *parsed*, so
///   the compressor is on no other path here at all;
/// - **the pages nobody renders.** This hash is over the whole document, so
///   the RGBA page's `/SMask`, the placeholder's grey rectangle and the JPEG's
///   verbatim bytes are in it. The fingerprint above renders page 0 and sees
///   none of them;
/// - **an unreferenced object.** A stream written and then not pointed at
///   changes the length and the numbering and changes nothing on any page.
///
/// The two hashes together are what attribute a failure. If both move, the
/// synthesiser changed; if only the fingerprint moved, the renderer did; if
/// only this one moved, the document changed in a way that draws the same —
/// which is a real change and worth a sentence in the commit either way.
#[cfg(feature = "comics")]
#[test]
fn the_synthesised_document_is_the_same_bytes_on_every_target() {
    let archive = cbz_page();
    let (pdf, report) = tinker_pdf::cbz::synthesise(
        tinker_pdf::Container::Zip,
        &archive,
        &tinker_pdf::cbz::Limits::DEFAULT,
    )
    .expect("the fixture archive synthesises");

    // The document this hash is about, asserted rather than assumed: four
    // pages, in natural order, with the GIF a placeholder and nothing else
    // degraded. A hash over the wrong document is stable and worthless.
    assert_eq!(
        report
            .pages()
            .iter()
            .map(|p| p.name.as_str())
            .collect::<Vec<_>>(),
        ["page2.png", "page3.png", "page4.gif", "page10.jpg"],
        "the fixture's pages are not the ones this hash was taken over"
    );
    assert_eq!(
        report.pages().iter().filter(|p| p.defect.is_some()).count(),
        1,
        "exactly one page is a placeholder: the GIF"
    );
    // Ruling 10: "it opened" and "it opened cleanly" stay distinguishable, and
    // for this archive the difference is one warning and no others. Without
    // this the fixture could be quietly damaged — an IDAT with a wrong
    // Adler-32 takes the decode route rather than passing through, renders the
    // same picture and reports a leniency only this count reads.
    assert_eq!(
        report.warnings().len(),
        1,
        "a well-formed archive opens with exactly the placeholder warning: {:?}",
        report.warnings()
    );
    assert_eq!(report.synthesised_bytes(), pdf.len());

    // Gap 29's routing table, entry by entry, in the document it produced. A
    // hash alone cannot say *why* it is what it is, and the failure this
    // guards is the one that leaves every picture correct: a build that quietly
    // decoded everything would render all four pages identically and would have
    // abandoned the whole design — the pass-through is what keeps a 200-page
    // archive's peak memory a multiple of the archive rather than of its pixel
    // count.
    for (needle, count, what) in [
        (
            &b"/Predictor 15"[..],
            3,
            "the indexed PNG passed through, and the RGBA one's colours and its \
             alpha are each behind row filters of their own",
        ),
        (b"/Mask [0 1]", 1, "8.9.6.4's colour key, from the tRNS run"),
        (
            b"/Indexed /DeviceRGB 15",
            1,
            "/hival from the palette's own length",
        ),
        (b"/SMask", 1, "the RGBA PNG was decoded and split"),
        (b"/DCTDecode", 1, "the JPEG reached the page as itself"),
        (b"/ImageMask", 0, "nothing here is a stencil"),
    ] {
        assert_eq!(
            pdf.windows(needle.len()).filter(|w| *w == needle).count(),
            count,
            "{what}: {} in the synthesised document",
            String::from_utf8_lossy(needle),
        );
    }

    // The two pass-throughs are byte-for-byte, which is the claim the design
    // rests on and the one a dictionary key cannot make: the JPEG's own bytes
    // and the PNG's own IDAT are *in* the document, not a re-encoding of them.
    let jpeg = grey_jpeg(16, 16);
    assert!(
        pdf.windows(jpeg.len()).any(|w| w == jpeg),
        "the JPEG was re-encoded rather than placed"
    );
    let indexed = indexed_png(40, 40);
    let find = |tag: &[u8]| {
        indexed
            .windows(4)
            .position(|w| w == tag)
            .expect("the fixture has this chunk")
    };
    // The IDAT's data begins after its type and ends four bytes (its own CRC)
    // before the IEND chunk's length field, which is four before its type.
    let idat = &indexed[find(b"IDAT") + 4..find(b"IEND") - 8];
    assert!(
        pdf.windows(idat.len()).any(|w| w == idat),
        "the IDAT was rebuilt rather than copied"
    );

    let hash: String = tinker_pdf_crypto::sha2::sha256(&pdf)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    assert_eq!(
        hash,
        "5f5deb642d0dd2134135a40ae3b0432a63811df8ad92e44ce473016e7407a0a2",
        "the synthesised document is not the bytes it was; see this test's doc \
         comment for what that means and how to tell it apart from a rendering \
         change. The document is {} bytes.",
        pdf.len()
    );
}

/// The bytes the XPS synthesiser hands `CosDocument::open`, hashed.
///
/// *Added August 2026, with gap 30 milestone 9,* in the pair gap 29's milestone
/// 6 established and for the reason it established it: **a rendered hash cannot
/// see object numbering, dictionary key order or stream framing**, because a
/// document renumbered or re-keyed parses to the same page tree and draws the
/// same picture. Ruling 4 is a claim about rendering; this is the second place
/// in this repository where a *written* document is an input to it, so the
/// written bytes get a claim of their own.
///
/// What it covers that the `xps` fingerprint above cannot:
///
/// - **milestone 5's writer, as structure rather than as pixels.** The Type0
///   font's five objects, the `/W` array built from the face's own `hmtx`, the
///   `/ToUnicode` CMap and the tiling pattern's `/Matrix` are all in these
///   bytes. The renderer reads them back and draws the same page whether the
///   `/W` array is written as one run or as forty;
/// - **the ODTTF part as it lands in the document.** 9.1.7.3's de-obfuscation
///   produces a face this build then *subsets*, and a subsetter that emitted
///   the whole 189 252-byte face would render identically;
/// - **the routing table, on a file this repository did not write.** WPF's
///   serialiser emits its images as **RGBA**, which is the one colour type gap
///   29's pass-through cannot take — no PDF filter produces an alpha channel —
///   so this package reaches the *decoder* and is split into samples and an
///   `/SMask`. That is the fallback route arriving from a real producer rather
///   than from a fixture written to exercise it, and the assertions below say
///   so: an `/SMask` is present, and there are two images behind row filters,
///   where a PNG that passes through is one.
///
/// The two hashes together attribute a failure. If both move, the synthesiser
/// changed; if only the fingerprint moved, the renderer did; if only this one
/// moved, the document changed in a way that draws the same — which is a real
/// change and worth a sentence in the commit either way.
#[cfg(feature = "xps")]
#[test]
fn the_synthesised_fixed_document_is_the_same_bytes_on_every_target() {
    let package = xps_package();
    let archive = tinker_pdf::cbz::open_archive(&package, &tinker_pdf_zip::Limits::DEFAULT)
        .expect("the package is a readable ZIP");
    let (pdf, report) = match tinker_pdf::xps::route(archive, &tinker_pdf::xps::Limits::DEFAULT) {
        tinker_pdf::xps::Routing::Document(pdf, report) => (pdf, report),
        tinker_pdf::xps::Routing::Refused(why) => panic!("the package was refused: {why}"),
        tinker_pdf::xps::Routing::NotXps(_) => panic!("the package is an XPS"),
    };

    // The document this hash is about, asserted rather than assumed. A hash
    // over the wrong document is stable and worthless, and for this package the
    // wrong document has a name: before milestone 3 these same bytes opened as
    // a one-page *comic* whose single page was the 32 x 32 PNG.
    assert_eq!(
        report.xps_dialect(),
        Some(tinker_pdf::xps::Dialect::Xps1),
        "WPF's serialiser writes the XPS 1.0 namespace, which is decision 3"
    );
    assert_eq!(report.pages().len(), 1, "one FixedPage");
    assert!(
        report.pages()[0].defect.is_none(),
        "the page is the markup's own, not a placeholder: {:?}",
        report.pages()[0].defect
    );
    // Ruling 10: "it opened" and "it opened cleanly" stay distinguishable.
    // Milestone 8 is where this package stopped owing anything, and the
    // assertion inverted then — while any element was unpainted the document
    // could not be silent, and now it must be.
    assert!(
        report.warnings().is_empty(),
        "this package renders with nothing owed: {:?}",
        report.warnings()
    );
    assert_eq!(report.synthesised_bytes(), pdf.len());

    // The structure only a byte hash pins, named entry by entry so a failure
    // says which half moved. A hash alone cannot say *why* it is what it is.
    for (needle, count, what) in [
        (&b"/PatternType 1"[..], 1, "the ImageBrush became a pattern"),
        (b"/Identity-H", 1, "9.7.6's Type0 encoding"),
        (b"/CIDToGIDMap", 1, "the CID is the glyph index"),
        (b"/ToUnicode", 1, "the run's UnicodeString is extractable"),
        (
            b"/SMask",
            1,
            "the RGBA part took gap 29's decoder and was split",
        ),
        (
            b"/Predictor 15",
            2,
            "and therefore did *not* pass through: RGBA is the one colour type \
             that cannot, because no PDF filter produces an alpha channel, so its \
             colours and its alpha are each behind row filters of their own",
        ),
        (b"/DCTDecode", 0, "this package holds no JPEG"),
        (b"/ImageMask", 0, "nothing here is a stencil"),
    ] {
        assert_eq!(
            pdf.windows(needle.len()).filter(|w| *w == needle).count(),
            count,
            "{what}: {} in the synthesised document",
            String::from_utf8_lossy(needle),
        );
    }

    // The picture is the part's own 32 x 32 and not the page's, which is the
    // shape of the original defect: before milestone 3 this package opened as a
    // comic whose one page *was* this image, at 32 x 32 points.
    for needle in [&b"/Width 32"[..], b"/Height 32"] {
        assert!(
            pdf.windows(needle.len()).any(|w| w == needle),
            "the image is the part's own size: {}",
            String::from_utf8_lossy(needle),
        );
    }

    // The ODTTF is **subsetted**, and the cheapest true statement of that is
    // that the whole document is smaller than the face it draws with: 9.1.7.3
    // de-obfuscates 189 252 bytes of Cascadia Mono and the run needs eight
    // glyphs of it. A build that embedded the face whole renders this page
    // identically, which is exactly the class of change no rendered hash sees.
    const DEOBFUSCATED_FACE: usize = 189_252;
    assert!(
        report.synthesised_bytes() < DEOBFUSCATED_FACE,
        "the document is {} bytes and the face it draws with is {DEOBFUSCATED_FACE}: \
         the subsetter is not running",
        report.synthesised_bytes(),
    );

    let hash: String = tinker_pdf_crypto::sha2::sha256(&pdf)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    assert_eq!(
        hash,
        "c6272e78054470577fa0b297e07af9e921188c4fa5205d8d83e7aaaf04c60889",
        "the synthesised fixed document is not the bytes it was; see this \
         test's doc comment for what that means and how to tell it apart from \
         a rendering change. The document is {} bytes.",
        pdf.len()
    );
}

/// The bytes the facade's default save writes for a page drawing a Type 1
/// font: its program cut down to the glyphs the page draws (FT-11.4,
/// `docs/design/subsetting.md`), the encrypted portion written again with
/// zero lead bytes, its three lengths stated and its `/CharSet` rewritten.
///
/// A run's output, recorded from `cargo test` on the first target it runs
/// on, which prints the value to paste, and held there on every other.
const SAVED_TYPE1_SUBSET: &str = "33bd9bbc2c0dc851958ca440bcf4a60e87fb53b46ccb0ff4a54fb3fe6d77c6a7";

/// A page drawing `AB` and `Aacute` in a Type 1 font whose program also
/// carries `C`, a subroutine only `C` calls and the flex and hint
/// subroutines 0 to 3.
fn type1_subset_page() -> Vec<u8> {
    use type1_support::{n, rect, CALLSUBR, CLOSEPATH, ENDCHAR, HLINETO, HSBW, RETURN, RMOVETO};
    let calls = |subr: i32| {
        [
            n(&[0, 800]),
            vec![HSBW],
            n(&[100, 0]),
            vec![RMOVETO],
            n(&[subr]),
            vec![CALLSUBR, CLOSEPATH, ENDCHAR],
        ]
        .concat()
    };
    let side = |length: i32| {
        [
            n(&[length]),
            vec![HLINETO],
            n(&[length]),
            vec![7],
            n(&[-length]),
            vec![HLINETO, RETURN],
        ]
        .concat()
    };
    let program = type1_support::program(
        &[
            (".notdef", [n(&[0, 800]), vec![HSBW, ENDCHAR]].concat()),
            ("A", calls(4)),
            ("B", rect(800, 50, 50, 600, 300)),
            ("C", calls(5)),
            ("acute", rect(300, 100, 750, 150, 150)),
            (
                "Aacute",
                [
                    n(&[0, 800]),
                    vec![HSBW],
                    n(&[0, 200, 50, 65, 194]),
                    type1_support::SEAC.to_vec(),
                ]
                .concat(),
            ),
        ],
        &[
            (0, vec![RETURN]),
            (1, vec![RETURN]),
            (2, vec![RETURN]),
            (3, vec![RETURN]),
            (4, side(500)),
            (5, side(300)),
        ],
        &[
            (65, "A"),
            (66, "B"),
            (67, "C"),
            (194, "acute"),
            (201, "Aacute"),
        ],
    );
    let widths = vec!["800"; 201 - 65 + 1].join(" ");
    render_support::raw_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 80] \
          /Resources << /Font << /F0 5 0 R >> >> /Contents 4 0 R >>"
            .to_vec(),
        render_support::raw_stream("", b"BT /F0 40 Tf 10 20 Td (AB\\311) Tj ET"),
        format!(
            "<< /Type /Font /Subtype /Type1 /BaseFont /Fixture /FirstChar 65 \
             /LastChar 201 /Widths [{widths}] /FontDescriptor 6 0 R >>"
        )
        .into_bytes(),
        b"<< /Type /FontDescriptor /FontName /Fixture /Flags 32 \
          /FontBBox [0 0 1000 1000] /ItalicAngle 0 /Ascent 1000 /Descent 0 \
          /CapHeight 700 /StemV 80 /FontFile 7 0 R /CharSet (/A/B/C/acute/Aacute) >>"
            .to_vec(),
        type1_support::font_file(&program),
    ])
}

/// **The default save of a Type 1 font's page is the same bytes on every
/// target** (FT-11.4). A rendered hash cannot see the program a save
/// writes — a subset that kept every glyph draws the same page — so the
/// written bytes get a claim of their own, as the synthesised documents' do.
#[test]
fn the_saved_type1_subset_is_the_same_bytes_on_every_target() {
    use tinker_pdf::write::{save, SaveOptions};

    let original = type1_subset_page();
    let doc = Document::open(original.clone()).expect("it opens");
    let mut editor = doc.editor();
    let saved = save(&mut editor, &SaveOptions::default());

    // The document this hash is about, asserted rather than assumed: one
    // program cut, keeping `.notdef`, A, B, Aacute and its accent, and
    // nothing left whole.
    let report = saved.fonts.report().expect("the font pass ran");
    assert!(report.untouched.is_empty(), "{report:?}");
    assert_eq!(report.subsetted.len(), 1, "{report:?}");
    assert!(report.subsetted[0].after < report.subsetted[0].before);
    let written = written_support::rewritten(
        "the saved Type 1 subset is the same bytes on every target",
        &original,
        &saved.bytes,
    );
    assert!(written.validate().is_empty());

    let hash = sha(&saved.bytes);
    println!("SAVED_TYPE1_SUBSET: {hash}");
    assert_eq!(
        hash,
        SAVED_TYPE1_SUBSET,
        "the saved Type 1 subset is not the bytes it was. The document is {} bytes.",
        saved.bytes.len()
    );
}

/// The bytes the facade's save writes for [`type1_subset_page`] when asked to
/// convert Type 1 programs: its program rewritten as a CFF by
/// `tinker_pdf_font::type1_to_cff`, cut by the CFF subsetter and written as
/// `/FontFile3 /Subtype /Type1C` (FT-11.8, `docs/design/subsetting.md`).
///
/// A run's output, recorded from `cargo test` on the first target it runs
/// on, which prints the value to paste, and held there on every other.
const SAVED_TYPE1_CONVERTED: &str =
    "bb3d94f19e18098276fc124d36464c71a5583ba8bb1c2edbbbf45274ba11f2c1";

/// **The converted Type 1 font's page is the same bytes on every target**
/// (FT-11.8): the conversion's charstrings, its charset and encoding and the
/// CFF subsetter's cut of them are bytes no render shows.
#[test]
fn the_converted_type1_font_is_the_same_bytes_on_every_target() {
    use tinker_pdf::write::{save, SaveOptions, Type1Programs};

    let original = type1_subset_page();
    let doc = Document::open(original.clone()).expect("it opens");
    let mut editor = doc.editor();
    let saved = save(
        &mut editor,
        &SaveOptions {
            type1: Type1Programs::Convert,
            ..SaveOptions::default()
        },
    );

    // The document this hash is about, asserted rather than assumed: one
    // program converted and cut, none left whole and none kept Type 1.
    let report = saved.fonts.report().expect("the font pass ran");
    assert!(report.untouched.is_empty(), "{report:?}");
    assert!(report.unconverted.is_empty(), "{report:?}");
    assert_eq!(report.subsetted.len(), 1, "{report:?}");
    assert!(report.subsetted[0].converted);
    assert!(report.subsetted[0].after < report.subsetted[0].before);
    let written = written_support::rewritten(
        "the converted Type 1 font is the same bytes on every target",
        &original,
        &saved.bytes,
    );
    assert!(written.validate().is_empty());

    let hash = sha(&saved.bytes);
    println!("SAVED_TYPE1_CONVERTED: {hash}");
    assert_eq!(
        hash,
        SAVED_TYPE1_CONVERTED,
        "the converted Type 1 font's page is not the bytes it was. The document is {} bytes.",
        saved.bytes.len()
    );
}

/// Every fingerprinted page's mark box (`docs/design/page-analysis.md`), as
/// [`the_mark_boxes_are_the_same_on_every_target`] prints it: the box in
/// points, each number at its shortest, and in pixels at 72 dpi as
/// `(x, y, width, height)`, or `none` for a page that paints nothing.
///
/// Every value is a run's output and is recorded from one, the four targets
/// agreeing, as a render fingerprint is.
const MARK_BOXES: &[(&str, &str)] = &[
    (
        "text",
        "(10.28, 40.0, 182.39999999999995, 69.8) (10, 30, 173, 30)",
    ),
    (
        "gs_text",
        "(10.28, 40.0, 182.39999999999995, 69.8) (10, 30, 173, 30)",
    ),
    ("curves", "(8.5, 8.5, 115.35, 85.35) (8, 14, 108, 78)"),
    ("shading", "(0.0, 0.0, 120.0, 80.0) (0, 0, 120, 80)"),
    ("blend", "(0.0, 0.0, 80.0, 80.0) (0, 0, 80, 80)"),
    ("pattern", "(8.0, 8.0, 110.0, 60.0) (8, 20, 102, 52)"),
    ("optional", "(3.5, 5.0, 116.5, 75.5) (3, 4, 114, 71)"),
    ("image", "(5.0, 15.0, 144.0, 115.0) (5, 5, 139, 100)"),
    ("transparency", "(0.0, 0.0, 120.0, 76.0) (0, 4, 120, 76)"),
    ("tiling", "(6.0, 6.0, 115.875, 78.375) (6, 1, 110, 73)"),
    ("jbig2", "(0.0, 3.0, 128.0, 120.0) (0, 0, 128, 117)"),
    ("mesh", "(0.0, 0.0, 120.0, 80.0) (0, 0, 120, 80)"),
    ("jpx", "(4.0, 12.0, 156.0, 48.0) (4, 12, 152, 36)"),
    #[cfg(feature = "comics")]
    ("cbz", "(0.0, 0.0, 40.0, 40.0) (0, 0, 40, 40)"),
    #[cfg(feature = "xps")]
    (
        "xps",
        "(75.0, 487.798828125, 225.0, 717.0) (75, 75, 150, 230)",
    ),
    #[cfg(feature = "epub")]
    (
        "epub",
        "(36.0, 53.903999999999996, 392.3280000000001, 533.208) (36, 114, 357, 481)",
    ),
    ("analytic_axial", "(0.0, 0.0, 16.0, 16.0) (0, 0, 16, 16)"),
    ("analytic_radial", "(0.0, 0.0, 16.0, 16.0) (0, 0, 16, 16)"),
    ("analytic_blend", "(0.0, 0.0, 48.0, 36.0) (0, 0, 48, 36)"),
    ("analytic_image", "(0.0, 0.0, 16.0, 16.0) (0, 0, 16, 16)"),
    ("default_spaces", "(0.0, 0.0, 120.0, 80.0) (0, 0, 120, 80)"),
    (
        "strokes",
        "(4.25, 2.6534189489476074, 86.35000000000001, 128.7876386078303) (4, 2, 83, 127)",
    ),
    ("bilevel", "(2.3, 5.85, 87.05, 160.9) (2, 4, 86, 156)"),
    ("icc", "(0.0, 0.0, 120.0, 80.0) (0, 0, 120, 80)"),
    (
        "jpeg_minified",
        "(3.3, 50.6, 106.7, 151.6) (3, 5, 104, 102)",
    ),
    ("jpx_minified", "(3.3, 12.8, 86.2, 76.1) (3, 3, 84, 65)"),
    ("intents", "(0.0, 0.0, 160.0, 60.0) (0, 0, 160, 60)"),
    #[cfg(feature = "cmap-predefined")]
    (
        "substituted_cjk",
        "(28.0, 28.0, 462.0, 101.6) (28, 18, 434, 74)",
    ),
    (
        "substituted_symbols",
        "(2.0, 3.0, 637.0, 372.0) (2, 12, 635, 369)",
    ),
    (
        "multiple_master",
        "(11.6, 12.8, 69.36, 33.0718792866941) (11, 26, 59, 22)",
    ),
    #[cfg(all(feature = "epub", feature = "hyphenation"))]
    (
        "hyphenation",
        "(42.0, 42.80400000000009, 248.1240000000001, 310.404) (42, 49, 207, 269)",
    ),
    #[cfg(feature = "svg")]
    (
        "colour_glyphs",
        "(24.0, 22.0, 136.0, 56.0) (24, 24, 112, 34)",
    ),
    ("overprint", "(0.0, 0.0, 60.0, 40.0) (0, 0, 60, 40)"),
    (
        "darkened_text",
        "(10.28, 40.0, 182.39999999999995, 69.8) (10, 30, 173, 30)",
    ),
    (
        "hinted_text",
        "(8.3046875, 23.33984375, 130.57937500000003, 81.59375) (8, 18, 123, 59)",
    ),
    (
        "variable_instances",
        "(11.6, 17.68, 103.60000000000002, 82.78) (11, 17, 93, 66)",
    ),
    (
        "variable_cff2",
        "(11.8, 24.87, 132.0, 74.2) (11, 25, 121, 51)",
    ),
    (
        "type42",
        "(10.0, 24.0, 182.39999999999995, 79.8) (10, 20, 173, 56)",
    ),
    (
        "metric_matched",
        "(10.758571428571429, 14.0, 69.00120169160567, 76.28) (10, 23, 60, 63)",
    ),
    (
        "edited",
        "(0.09999999999999964, 8.649999999999999, 285.0, 200.0) (0, 0, 285, 192)",
    ),
    #[cfg(all(feature = "fallback-fonts", feature = "html"))]
    (
        "fallback_produced",
        "(42.516, 62.672000000000004, 102.264, 151.16) (42, 48, 61, 90)",
    ),
    // With `bundled-fonts` as well, the page's font's Liberation substitute draws the
    // summation, which it has, and the lookup the four letters it lacks
    // (`substitute_glyph_by_cmap`).
    #[cfg(all(feature = "fallback-fonts", not(feature = "bundled-fonts")))]
    (
        "fallback_read",
        "(21.032, 34.0, 199.224, 58.24) (21, 21, 179, 25)",
    ),
    #[cfg(all(feature = "fallback-fonts", feature = "bundled-fonts"))]
    (
        "fallback_read",
        "(21.032, 34.0, 195.5625, 58.24) (21, 21, 175, 25)",
    ),
];

/// **The page analysis's box is the same number on every target.** The box is
/// arithmetic over every path, glyph outline, image square and clip a page
/// draws — Bézier extremes found through a square root, a stroke's outline
/// from the stroker, the page's view transform rounded outward — so a target
/// whose arithmetic differs moves a box as it would move a pixel. Each
/// fingerprinted page is analysed with the default options and its box held
/// to [`MARK_BOXES`]; a mismatch prints the lines to paste, under the render
/// fingerprints' rule: two targets that disagree are a determinism bug, never
/// a table edit.
#[test]
fn the_mark_boxes_are_the_same_on_every_target() {
    assert_eq!(
        MARK_BOXES.len(),
        GOLDEN.len(),
        "every page has a box, or the test passes by not looking"
    );
    let mut wrong = Vec::new();
    for fixture in GOLDEN {
        let (document, at) = opened(fixture);
        let page = document.page(at).expect("a page");
        let actual = match page.analysis(&(fixture.options)()).marks {
            Some(marks) => format!(
                "{:?} {:?}",
                marks.points,
                (
                    marks.pixels.x,
                    marks.pixels.y,
                    marks.pixels.width,
                    marks.pixels.height
                )
            ),
            None => "none".to_string(),
        };
        let want = MARK_BOXES
            .iter()
            .find(|(n, _)| *n == fixture.name)
            .map(|(_, b)| *b)
            .unwrap_or_default();
        if actual != want {
            let name = fixture.name;
            wrong.push(format!("    (\"{name}\", \"{actual}\"),"));
        }
    }
    assert!(
        wrong.is_empty(),
        "the mark boxes do not match the committed table.\n\n\
         If two targets disagree, this is a determinism bug: do not update the \
         table. If the analysis changed on purpose, paste these in:\n\n{}\n",
        wrong.join("\n")
    );
}

/// The same document rendered twice in one process must agree, which is the
/// weaker property but catches anything reading uninitialised memory or
/// iterating a hash map.
#[test]
fn rendering_is_stable_within_one_process() {
    for fixture in GOLDEN {
        let name = fixture.name;
        assert_eq!(
            fingerprint(fixture),
            fingerprint(fixture),
            "{name} renders the same twice"
        );
    }
}

/// **A retained page is the page**: every fingerprinted page, recorded once
/// with `Page::display_list` and replayed at the fingerprints' own scale and
/// at three others, is byte-equal to a direct render — pixels, size, format
/// and warnings — with and without its annotations.
///
/// Added with the retained-page row, September 2026, and **not a new
/// fingerprint**: the table above is untouched, and a hash here would be
/// wrong in kind. This is an equality between two paths through the same
/// renderer, which is `streaming_determinism.rs`'s shape, and it sits here
/// rather than there because the row's exit criterion names these pages —
/// every operator family this file has ever enrolled, groups, soft masks,
/// tiling cells, meshes, both image codecs and all three synthesised formats.
/// One recording serves all four scales, which is the property the row is
/// about: nothing recorded is a pixel.
#[test]
fn a_display_list_replays_every_fingerprinted_page_byte_for_byte() {
    for fixture in GOLDEN {
        let (document, at) = opened(fixture);
        let page = document.page(at).expect("a page");
        let list = page.display_list();
        assert!(
            !list.is_empty(),
            "{}: the page recorded no calls",
            fixture.name
        );
        // 1.0 is the scale every fingerprint above is taken at.
        for scale in [1.0, 0.5, 1.5, 2.25] {
            for annotations in [true, false] {
                let options = RenderOptions {
                    scale,
                    annotations,
                    ..(fixture.options)()
                };
                let direct = page.render(&options);
                let replayed = list.render(&options);
                let what = format!("{} at {scale}x, annotations {annotations}", fixture.name);
                assert_eq!(
                    (replayed.width, replayed.height, replayed.format),
                    (direct.width, direct.height, direct.format),
                    "{what}: a different bitmap shape"
                );
                if replayed.data != direct.data {
                    let differing = replayed
                        .data
                        .iter()
                        .zip(direct.data.iter())
                        .filter(|(a, b)| a != b)
                        .count();
                    panic!(
                        "{what}: the replay is not the page -- {differing} of {} bytes differ",
                        direct.data.len()
                    );
                }
                assert_eq!(
                    replayed.warnings, direct.warnings,
                    "{what}: the replay reported differently"
                );
            }
        }
    }
}

/// **A command stream is the page** (RC-18.4): every fingerprinted page's
/// stream, written once with `Page::command_stream`, parsed with
/// `CommandStream::parse` and replayed through the engine's own renderer at
/// the fingerprints' own scale and at three others, with and without its
/// annotations, is byte-equal to a direct render — pixels, size, format and
/// warnings — and reads back to the bytes it was written as.
///
/// **Not a new fingerprint**: an equality between two paths through one
/// renderer, as the display list's replay above is. The stream holds no
/// pixel, so one stream serves all four scales — an image's decode at every
/// reduction a draw can ask for is in it — which is the property RC-18 is
/// about: a host draws the page with no document behind it.
#[test]
fn a_command_stream_replays_every_fingerprinted_page_byte_for_byte() {
    for fixture in GOLDEN {
        let (document, at) = opened(fixture);
        let page = document.page(at).expect("a page");
        let bytes = page.command_stream();
        let stream = CommandStream::parse(&bytes)
            .unwrap_or_else(|error| panic!("{}: the stream does not read: {error}", fixture.name));
        assert_eq!(
            stream.to_bytes(),
            bytes,
            "{}: the stream reads back to the bytes it was written as",
            fixture.name
        );
        assert_eq!(
            stream.page_index(),
            at,
            "{}: the page it is of",
            fixture.name
        );
        // 1.0 is the scale every fingerprint above is taken at.
        for scale in [1.0, 0.5, 1.5, 2.25] {
            for annotations in [true, false] {
                // The defaults whatever the fixture's options: a stream draws
                // as a render with overprint simulation off, which is what
                // it is held to here (`CommandStream::render`).
                let options = RenderOptions {
                    scale,
                    annotations,
                    ..RenderOptions::default()
                };
                let direct = page.render(&options);
                let replayed = stream.render(&options);
                let what = format!("{} at {scale}x, annotations {annotations}", fixture.name);
                assert_eq!(
                    (replayed.width, replayed.height, replayed.format),
                    (direct.width, direct.height, direct.format),
                    "{what}: a different bitmap shape"
                );
                assert_eq!(
                    stream.pixel_size(&options),
                    page.pixel_size(&options),
                    "{what}: a different page size"
                );
                if replayed.data != direct.data {
                    let differing = replayed
                        .data
                        .iter()
                        .zip(direct.data.iter())
                        .filter(|(a, b)| a != b)
                        .count();
                    panic!(
                        "{what}: the stream is not the page -- {differing} of {} bytes differ",
                        direct.data.len()
                    );
                }
                assert_eq!(
                    replayed.warnings, direct.warnings,
                    "{what}: the stream reported differently"
                );
            }
        }
    }
}

/// Every fingerprinted page's command stream, by the SHA-256 of its bytes.
///
/// A stream holds every number it carries by its bits — the states' and the
/// paths' reals, outlines from the faces, images decoded at each reduction,
/// shadings' coordinates — so a target that computes any of them differently
/// writes other bytes. The values are a run's, recorded with the four targets
/// agreeing; [`the_command_stream_is_the_same_bytes_on_every_target`] prints
/// the lines to paste.
const COMMAND_STREAMS: &[(&str, &str)] = &[
    (
        "text",
        "7cdfc752b8b5e3e16e68dbf8b8a8a547639c6fe1d4fd672ce024f02f23d1d3b2",
    ),
    (
        "gs_text",
        "fae2b9e9d986b8d9687513cc003de9ea748b8ed310910e20e6b92fc65fb4955f",
    ),
    (
        "curves",
        "888ce6e42ef782da4440468c7569a391c7e4daedb252b5f75b977ed45ad85c28",
    ),
    (
        "shading",
        "c0eb0d5b70c184d51b6aaa41ef7d202c0bf985914352c6dbac8dfb78f71b9387",
    ),
    (
        "blend",
        "f56bbafbd74f6f264a86ae326e1cec592f3cca9a97c795b823f5dc156c000519",
    ),
    (
        "pattern",
        "4147d62dde65be6ac777471bb7de7138463c3e264b930328497a732b34b2ad30",
    ),
    (
        "optional",
        "e0fd3539fa1fc45cb5eaaae30fe7edc34468c53a1cdb4b0214b40fefb8c23e1c",
    ),
    (
        "image",
        "704fc0dd830668b17c9c779b2899425c3aa8438cbd019b48510f6c0763fe9f0b",
    ),
    (
        "transparency",
        "5415cdac2a69de7743e884b5355b530eae50c56b487fb822a6818eca654265dc",
    ),
    (
        "tiling",
        "a8f29da939b1c6f7cb95cf5f6a568407cc197b3800959593b7b1f3c692e17330",
    ),
    (
        "jbig2",
        "d5ba87fc632697ea4d61679067b0f765dc05d57e133306357bedd876c066b111",
    ),
    (
        "mesh",
        "575e2d99ba68a6fa39484fb01175b4abf31a3dab8b746ddd41b774e35c8044a1",
    ),
    (
        "jpx",
        "1067f7a7830952a90221954361e3c003934124c4c953ab5e82693f576d714b74",
    ),
    #[cfg(feature = "comics")]
    (
        "cbz",
        "86416231c78a5c04380e2db5efe337783c669d078a9b480b6b2f1d65aa6ec75e",
    ),
    #[cfg(feature = "xps")]
    (
        "xps",
        "68c729d06aca71da6a69268427dc225b16a112f794969d59d64a10d3eace4d2e",
    ),
    #[cfg(all(feature = "epub", not(feature = "fallback-scripts")))]
    (
        "epub",
        "af4277cb07359e8b61054dc58bb96f676876e56940731cbd15a775f70173ca6d",
    ),
    // Where the build carries the `fallback-scripts` faces, Noto Sans draws
    // the page's NON-BREAKING HYPHEN (FT-02.5), under a resource named for
    // its slot among the faces the build carries, which FT-01's region
    // faces move.
    #[cfg(all(
        feature = "epub",
        feature = "fallback-scripts",
        not(feature = "cjk-fonts")
    ))]
    (
        "epub",
        "08f204cea526185886cc0dd299ee44cd6a1b235a8772775d55e82caee665665c",
    ),
    #[cfg(all(feature = "epub", feature = "fallback-scripts", feature = "cjk-fonts"))]
    (
        "epub",
        "5b040f7c38e1098e08f3ab5533f149aa6eef28aa3e448381aae787379bd352c4",
    ),
    (
        "analytic_axial",
        "bbe80def825f81baa80e20efe585b90c73f2d573995e05a0ad84b346d3880e44",
    ),
    (
        "analytic_radial",
        "5b40fae34cd396946d20bd8ee15bc39b6e604f433c446ace06f360a2353ce732",
    ),
    (
        "analytic_blend",
        "2db80680446eb8681b04032feee425ba14ef0f6e807ecc9243a68b2e1c79dfbb",
    ),
    (
        "analytic_image",
        "d4934be4c7ff93f8586d894dc6867f417a065ac2abe4d556290412684669acad",
    ),
    (
        "default_spaces",
        "5df1222b756acad60b1e9936610f9fa28950f3a3448d637be32b69a4c7821744",
    ),
    (
        "strokes",
        "5c9eafd80cb56116ad5e6fa67bab5ff95654f52b814d3c742908141c9b5c0a07",
    ),
    (
        "bilevel",
        "dc0acc6fb85eb73bea1c5ccfef0f0dbd2314b207b0bface41e5ff50ce3934c6e",
    ),
    (
        "icc",
        "08b5524eb7e7f48df1318de1262368ace30cf162ed2bcadf85ac8638c193abc4",
    ),
    (
        "jpeg_minified",
        "823a609e12868c150122edc2012d16aa8fb76eb72b4ceecda0277a1f59074548",
    ),
    (
        "jpx_minified",
        "c09833f6089a0ba76c3b36034dadf142da290990d9ce4ac9f91b019cda66036a",
    ),
    (
        "intents",
        "02ff4b2da2c0a6965a95c2eb5ba8063681ad1eb36d2133b3fcecaaabda1851aa",
    ),
    #[cfg(feature = "cmap-predefined")]
    (
        "substituted_cjk",
        "14e4a13aed8435e759e532e6a9917495ac71be3ca964145c743fa4e6581816dd",
    ),
    (
        "substituted_symbols",
        "0208d158127e93a9038ba9b6ab0081500ff169964168984e42f76161435b14dc",
    ),
    (
        "multiple_master",
        "2543af5d62329e1678b078fd85e6aad9dffee276d3d947b07ad39ac452e155cf",
    ),
    #[cfg(all(feature = "epub", feature = "hyphenation"))]
    (
        "hyphenation",
        "62e8662b8b07310240ed931f06e7b0d732be15b180f1fd812e8b7b210ca04e03",
    ),
    #[cfg(feature = "svg")]
    (
        "colour_glyphs",
        "3aa52a237bf3c892286d58b0fa4a0f315efe50adced96e870c86f51989ed08e6",
    ),
    (
        "overprint",
        "9103265fdbbe23c1ffaf7e2642d3ed869c520fc0206d041ec436925687e91cad",
    ),
    (
        "darkened_text",
        "7cdfc752b8b5e3e16e68dbf8b8a8a547639c6fe1d4fd672ce024f02f23d1d3b2",
    ),
    (
        "hinted_text",
        "b8139e0d882c0a00f2c95c3f10a4e6ce5cccbcf2974bdf73051ec62b0ddd1b6a",
    ),
    (
        "variable_instances",
        "d289a092b25a3ee906ddc16a95df56874c3aafcb2e48cf0dcb87885e0f5892fb",
    ),
    (
        "variable_cff2",
        "44f83064de1f096cce4c0c9211e24a812f1a877010fdb2b65b0721c98250407a",
    ),
    (
        "type42",
        "4a8b18f51f1b445b734c5a66d3c2a0cad0ca2aa38def6a3100fbce581869191c",
    ),
    (
        "metric_matched",
        "6d71338f5762684f5b73b7edfc2b494212e6c7a0f8edc25751a286313cb98d18",
    ),
    (
        "edited",
        "ed20698d8937ca63ca3aca21c8eecb1be65893b31f347b2d1438234369163eb7",
    ),
    // With `bundled-fonts` as well, the page's standard-14 spaces are drawn through their
    // Liberation substitute and not through the reading path: the pixels are the same, the
    // stream is not.
    #[cfg(all(feature = "fallback-fonts", not(feature = "bundled-fonts")))]
    (
        "fallback_produced",
        "7ebe3234901e549d2a89e75f29a2423e845f330387bbc8dcaa4edd10c74ea758",
    ),
    #[cfg(all(feature = "fallback-fonts", feature = "bundled-fonts"))]
    (
        "fallback_produced",
        "49eb042b0ea4f896a1868a2cf1c596229d51273279d86960085fee005e16c161",
    ),
    // With `bundled-fonts` as well, the page's font's Liberation substitute draws the
    // summation, which it has, and the lookup the four letters it lacks
    // (`substitute_glyph_by_cmap`).
    #[cfg(all(feature = "fallback-fonts", not(feature = "bundled-fonts")))]
    (
        "fallback_read",
        "213e982b86b57b820dfeab6d4b56407e5c94214e0ed532b3b079a800b878ebbd",
    ),
    #[cfg(all(feature = "fallback-fonts", feature = "bundled-fonts"))]
    (
        "fallback_read",
        "6787bcab9423179fd9043b82af9858f38cdd9fe708b1d375a6b4adb988dcdabf",
    ),
];

/// **The command stream is the same bytes on every target** (RC-18.4): every
/// fingerprinted page's stream hashed and held to [`COMMAND_STREAMS`]; a
/// mismatch prints the lines to paste, under the render fingerprints' rule.
#[test]
fn the_command_stream_is_the_same_bytes_on_every_target() {
    assert_eq!(
        COMMAND_STREAMS.len(),
        GOLDEN.len(),
        "every page has a stream hash, or the test passes by not looking"
    );
    let mut wrong = Vec::new();
    for fixture in GOLDEN {
        let (document, at) = opened(fixture);
        let bytes = document.page(at).expect("a page").command_stream();
        let actual: String = tinker_pdf_crypto::sha2::sha256(&bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let want = COMMAND_STREAMS
            .iter()
            .find(|(n, _)| *n == fixture.name)
            .map(|(_, h)| *h)
            .unwrap_or_default();
        if actual != want {
            let name = fixture.name;
            wrong.push(format!("    (\"{name}\", \"{actual}\"),"));
        }
    }
    assert!(
        wrong.is_empty(),
        "the command streams do not match the committed table.\n\n\
         If two targets disagree, this is a determinism bug: do not update the \
         table. If the stream changed on purpose, paste these in:\n\n{}\n",
        wrong.join("\n")
    );
}

/// **What a document keeps across its renders draws what computing it again
/// draws** (`docs/design/performance.md`, P-16): every fingerprinted page,
/// rendered twice through a document whose budget keeps everything its
/// renders compute — so the second render is served by the document's cache
/// — and twice through one whose budget of zero keeps nothing, so that every
/// request computes again, hashes to its committed fingerprint each time and
/// reports what a render with no budget reports.
///
/// **Not a new fingerprint**: the table above is untouched, and a page that
/// disagrees with it here is a finding about the cache — a value that is not
/// a function of its key — or, where only one target disagrees, a
/// determinism bug, never a reason to edit the table. Each kind the cache
/// keeps is under this test as it lands, since the page renders through every
/// kind the document keeps. So that it cannot stop exercising the cache
/// unnoticed, the warm second renders must find something kept between them,
/// and the starved ones nothing.
#[test]
fn warm_and_starved_caches_render_the_fingerprints() {
    let budgets = [
        ("warm", CacheLimits::new(256 << 20)),
        ("starved", CacheLimits::new(0)),
    ];
    let mut wrong = Vec::new();
    let mut hits = [0u64; 2];
    for fixture in GOLDEN {
        let counting = RenderOptions {
            stats: true,
            ..(fixture.options)()
        };
        let want = FINGERPRINTS
            .iter()
            .find(|(n, _)| *n == fixture.name)
            .map(|(_, h)| *h)
            .expect("every page has a fingerprint");
        let (document, at) = opened(fixture);
        let plain = document
            .page(at)
            .expect("a page")
            .render(&(fixture.options)());
        for (which, (label, limits)) in budgets.iter().enumerate() {
            let budgeted = document.clone().with_cache_limits(*limits);
            let page = budgeted.page(at).expect("a page");
            for pass in ["first", "second"] {
                let bitmap = page.render(&counting);
                let stats = bitmap.stats.expect("a counted render hands its stats back");
                if pass == "second" {
                    hits[which] += stats.cache_hits;
                }
                let actual = hashed(fixture, &bitmap);
                if actual != want {
                    wrong.push(format!(
                        "{} {label}, {pass} render: {actual}, committed {want}",
                        fixture.name
                    ));
                }
                if bitmap.warnings != plain.warnings {
                    wrong.push(format!(
                        "{} {label}, {pass} render: reported {:?} where a render with no \
                         budget reports {:?}",
                        fixture.name, bitmap.warnings, plain.warnings
                    ));
                }
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "a render through the document's cache is not the page its fingerprint \
         pins. A kept entry is what computing it again computes, so this is a \
         finding about the cache, or, where only one target disagrees, a \
         determinism bug -- never a reason to edit the table:\n{}",
        wrong.join("\n")
    );
    assert!(
        hits[0] > 0,
        "the warm second renders found nothing kept, so this test measured no hit"
    );
    assert_eq!(hits[1], 0, "a budget of zero keeps nothing to find");
}

/// **The `icc` page rendered twice through one document is its fingerprint
/// both times** (`docs/design/icc.md`, P-22, "The document cache: its key
/// and its charge"): under a budget with room for everything it computes,
/// its first render compiles its profiles' transforms and keeps them under
/// each profile's bytes, the second compiles none and finds every one kept,
/// and both hash to the page's committed fingerprint.
///
/// **Not a new fingerprint**: the table above is untouched, and a page that
/// disagrees with it here is a finding about the kept transforms, never a
/// reason to edit the table.
#[test]
fn the_icc_page_rendered_twice_through_one_document_is_its_fingerprint() {
    let fixture = GOLDEN
        .iter()
        .find(|fixture| fixture.name == "icc")
        .expect("the icc page is fingerprinted");
    let want = FINGERPRINTS
        .iter()
        .find(|(name, _)| *name == "icc")
        .map(|(_, hash)| *hash)
        .expect("the icc page has a fingerprint");
    let (document, at) = opened_under(fixture, CacheLimits::new(256 << 20));
    let page = document.page(at).expect("a page");
    let counting = RenderOptions {
        stats: true,
        ..RenderOptions::default()
    };
    let first = page.render(&counting);
    let second = page.render(&counting);
    let (compiled, kept) = (
        first.stats.expect("a counted render hands its stats back"),
        second.stats.expect("a counted render hands its stats back"),
    );
    assert!(
        compiled.icc_transform_misses > 0,
        "the first render compiled the page's profiles: {compiled:?}"
    );
    assert_eq!(
        kept.icc_transform_misses, 0,
        "the second render compiled none: {kept:?}"
    );
    assert!(
        kept.icc_transform_hits >= compiled.icc_transform_misses,
        "and found every one kept: {kept:?}"
    );
    for (which, bitmap) in [("first", &first), ("second", &second)] {
        assert_eq!(
            hashed(fixture, bitmap),
            want,
            "the {which} render of the icc page through one document is not its              fingerprint: a kept transform is what compiling it again compiles, so this              is a finding about the cache, never a reason to edit the table"
        );
    }
}

/// **The `tiling` page rendered twice through one document is its
/// fingerprint both times** (row P-23): under a budget with room for
/// everything it computes, its first render rasterises its patterns' cells
/// and keeps them, the second rasterises none and finds every one kept — the
/// uncoloured cell in the colour each fill gives it — and both hash to the
/// page's committed fingerprint, on every target the roster runs on.
///
/// **Not a new fingerprint**: the table above is untouched, and a page that
/// disagrees with it here is a finding about the kept cells, never a reason
/// to edit the table.
#[test]
fn the_tiling_page_rendered_twice_through_one_document_is_its_fingerprint() {
    let fixture = GOLDEN
        .iter()
        .find(|fixture| fixture.name == "tiling")
        .expect("the tiling page is fingerprinted");
    let want = FINGERPRINTS
        .iter()
        .find(|(name, _)| *name == "tiling")
        .map(|(_, hash)| *hash)
        .expect("the tiling page has a fingerprint");
    let (document, at) = opened_under(fixture, CacheLimits::new(256 << 20));
    let page = document.page(at).expect("a page");
    let counting = RenderOptions {
        stats: true,
        ..RenderOptions::default()
    };
    let first = page.render(&counting);
    let second = page.render(&counting);
    let (drawn, kept) = (
        first.stats.expect("a counted render hands its stats back"),
        second.stats.expect("a counted render hands its stats back"),
    );
    assert!(
        drawn.tiling_cells_rasterised > 0,
        "the first render rasterised the page's cells: {drawn:?}"
    );
    assert_eq!(
        kept.tiling_cells_rasterised, 0,
        "the second render rasterised none: {kept:?}"
    );
    for (which, bitmap) in [("first", &first), ("second", &second)] {
        assert_eq!(
            hashed(fixture, bitmap),
            want,
            "the {which} render of the tiling page through one document is not its \
             fingerprint: a kept cell is what drawing it again draws, so this is a finding \
             about the cache, never a reason to edit the table"
        );
    }
}

/// `fixture` opened as [`opened`] opens it, with `limits` stated at open, so
/// that the document's parsed objects are charged to the budget beside its
/// cache.
fn opened_under(fixture: &Fixture, limits: CacheLimits) -> (Document, u32) {
    match fixture.open {
        Open::Closed => (
            converted(
                "opened under a budget",
                Document::open_with(
                    (fixture.build)(),
                    &OpenOptions::default().with_cache_limits(limits),
                )
                .expect("it opens"),
            ),
            0,
        ),
        Open::Book { page, at } => (
            converted(
                "opened under a budget",
                Document::open_with(
                    (fixture.build)(),
                    &OpenOptions::at_page(page.0, page.1)
                        .with_fonts(book_face())
                        .with_cache_limits(limits),
                )
                .expect("it opens"),
            ),
            at,
        ),
        #[cfg(feature = "cmap-predefined")]
        Open::Substituted => (
            converted(
                "opened under a budget",
                Document::open_with(
                    (fixture.build)(),
                    &OpenOptions::default()
                        .with_fonts(substitute_face())
                        .with_cache_limits(limits),
                )
                .expect("it opens"),
            ),
            0,
        ),
        Open::Symbolic => (
            converted(
                "opened under a budget",
                Document::open_with(
                    (fixture.build)(),
                    &OpenOptions::default()
                        .with_fonts(symbolic_face())
                        .with_cache_limits(limits),
                )
                .expect("it opens"),
            ),
            0,
        ),
        Open::Matched => (
            converted(
                "opened under a budget",
                Document::open_with(
                    (fixture.build)(),
                    &OpenOptions::default()
                        .with_fonts(matched_face())
                        .with_metric_matching(true)
                        .with_cache_limits(limits),
                )
                .expect("it opens"),
            ),
            0,
        ),
        #[cfg(all(feature = "epub", feature = "hyphenation"))]
        Open::Hyphenated { page, at } => (
            converted(
                "opened under a budget",
                Document::open_with(
                    (fixture.build)(),
                    &OpenOptions::at_page(page.0, page.1)
                        .with_fonts(book_face())
                        .with_cache_limits(limits),
                )
                .expect("it opens"),
            ),
            at,
        ),
    }
}

/// **A budget stated at open renders the fingerprints too**
/// (`docs/design/performance.md`, P-16.8): every fingerprinted page, opened
/// with a budget that keeps everything — its parsed objects charged beside
/// its cache — and with a budget of zero, under which no parsed object is
/// kept and every read parses again, rendered twice each, hashes to its
/// committed fingerprint every time and reports what a render with no budget
/// reports. A parse is a function of the document's immutable bytes, so an
/// object dropped and read again is the object it was.
///
/// **Not a new fingerprint**: the table is untouched, and a page that
/// disagrees with it here is a finding about the object store under a
/// budget, never a reason to edit the table.
#[test]
fn budgets_stated_at_open_render_the_fingerprints() {
    let budgets = [
        ("warm at open", CacheLimits::new(256 << 20)),
        ("starved at open", CacheLimits::new(0)),
    ];
    let mut wrong = Vec::new();
    for fixture in GOLDEN {
        let want = FINGERPRINTS
            .iter()
            .find(|(n, _)| *n == fixture.name)
            .map(|(_, h)| *h)
            .expect("every page has a fingerprint");
        let (document, at) = opened(fixture);
        let plain = document
            .page(at)
            .expect("a page")
            .render(&(fixture.options)());
        for (label, limits) in &budgets {
            let (budgeted, page_at) = opened_under(fixture, *limits);
            assert_eq!(page_at, at);
            assert!(
                budgeted.cos().objects_charged(),
                "{} {label}: the parsed objects are charged",
                fixture.name
            );
            for pass in ["first", "second"] {
                let bitmap = budgeted
                    .page(at)
                    .expect("a page")
                    .render(&(fixture.options)());
                let actual = hashed(fixture, &bitmap);
                if actual != want {
                    wrong.push(format!(
                        "{} {label}, {pass} render: {actual}, committed {want}",
                        fixture.name
                    ));
                }
                if bitmap.warnings != plain.warnings {
                    wrong.push(format!(
                        "{} {label}, {pass} render: reported {:?} where a render with no \
                         budget reports {:?}",
                        fixture.name, bitmap.warnings, plain.warnings
                    ));
                }
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "a render under a budget stated at open is not the page its fingerprint \
         pins. A parsed object read again is the object it was, so this is a \
         finding about the object store, or, where only one target disagrees, a \
         determinism bug -- never a reason to edit the table:\n{}",
        wrong.join("\n")
    );
}

/// The bytes the EPUB reader hands `CosDocument::open`, hashed.
///
/// *Added August 2026, with gap 31 milestone 13,* in the pair gap 29's
/// milestone 6 established and gap 30's milestone 9 repeated, and for the
/// reason they established it: **a rendered hash cannot see object numbering,
/// dictionary key order or stream framing**, because a document renumbered or
/// re-keyed parses to the same page tree and draws the same picture. Ruling 4
/// is a claim about rendering; this is the third place in this repository where
/// a *written* document is an input to it.
///
/// What it covers that the `epub` fingerprint above cannot:
///
/// - **milestone 5's annotations and outline.** Eight `/Link` annotations and
///   an `/Outlines` tree are in these bytes and on **no** rendered page: an
///   annotation is not content, so a build that wrote none would render this
///   book identically. That is a whole milestone of gap 31 that no fingerprint
///   in this file can see;
/// - **the pages nobody renders.** This hash is over all seven, so the cover
///   this build refuses as SVG, the title page and the navigation document are
///   in it. The fingerprint renders page 3 and sees none of them;
/// - **the page count itself**, which for a book is a function of the caller's
///   argument rather than of the file, and is the subject of
///   [`a_book_is_stable_at_each_page_box_and_the_two_boxes_differ`].
///
/// The two hashes together attribute a failure. If both move, the reader or the
/// writer changed; if only the fingerprint moved, the renderer did; if only
/// this one moved, the document changed in a way that draws the same --- which
/// is a real change and worth a sentence in the commit either way.
#[cfg(feature = "epub")]
#[test]
fn the_synthesised_book_is_the_same_bytes_on_every_target() {
    let (pdf, report) = synthesise_book(BOOK_BOX);

    // The document this hash is about, asserted rather than assumed. A hash
    // over the wrong document is stable and worthless, and for a book the wrong
    // document has two names: before milestone 3 these bytes opened as a
    // one-page *comic* whose page was the cover, and before milestone 8 they
    // opened as five grey placeholders.
    assert_eq!(
        report.layout(),
        Some(tinker_pdf::epub::BookLayout::default()),
        "the report says which box it was laid out at, and it is the default"
    );
    assert_eq!(
        report
            .pages()
            .iter()
            .map(|page| page.name.as_str())
            .collect::<Vec<_>>(),
        [
            "EPUB/text/cover.xhtml",
            "EPUB/text/title_page.xhtml",
            "EPUB/nav.xhtml",
            "EPUB/text/ch001.xhtml",
            "EPUB/text/ch001.xhtml",
            "EPUB/text/ch001.xhtml",
            "EPUB/text/ch002.xhtml",
        ],
        "seven pages from five itemrefs, and chapter one takes three of them"
    );
    assert!(
        report.pages().iter().all(|page| page.defect.is_none()),
        "no page is a placeholder: {:?}",
        report.pages().iter().find(|page| page.defect.is_some())
    );
    assert_eq!(report.synthesised_bytes(), pdf.len());

    // What the book cost, entry by entry. Milestone 13 published these so that
    // `bounds_ledger.rs`'s third yardstick could be checked against a real book
    // rather than argued, and pinning them here is what stops the yardstick's
    // input from drifting under it.
    let cost = report.book_cost().expect("a book has a cost");
    assert_eq!(
        [
            cost.manifest_items,
            cost.spine_items,
            cost.css_tokens,
            cost.css_rules,
            cost.css_declarations,
            cost.selector_matches,
            cost.boxes,
            cost.break_work,
            cost.layout_work,
            cost.pages,
        ],
        [8, 5, 9_026, 297, 624, 1_240, 386, 4_103, 39, 7],
        "the book did not cost what this hash was taken over"
    );

    // The structure only a byte hash pins, named entry by entry so a failure
    // says which half moved. The annotations are counted by their subtype:
    // since the book is tagged, `/Link` is also a structure type and the
    // marked-content tag of its sequences, and a bare `/Link` counted those.
    for (needle, count, what) in [
        (
            &b"/Subtype /Link"[..],
            8,
            "milestone 5's annotations, on no rendered page",
        ),
        (
            b"/S /Link",
            7,
            "the `<a>` elements holding them, as /Link structure elements",
        ),
        (b"/Outlines", 2, "the navigation document, as an outline"),
        (
            b"/FontFile2",
            usize::from(cfg!(feature = "fallback-scripts")),
            "the book embeds no face, so the writer has none to subset: this is \
             the `FontProvider` handover, as a zero, but for the Noto Sans that \
             draws the NON-BREAKING HYPHEN where the build carries it",
        ),
        (b"/DCTDecode", 0, "the cover is SVG and is refused by name"),
        (b"/ImageMask", 0, "nothing here is a stencil"),
    ] {
        assert_eq!(
            pdf.windows(needle.len()).filter(|w| *w == needle).count(),
            count,
            "{what}: {} in the synthesised book",
            String::from_utf8_lossy(needle),
        );
    }

    let hash = sha(&pdf);
    assert_eq!(
        hash,
        book_digests().0,
        "the synthesised book is not the bytes it was; see this test's doc \
         comment for what that means and how to tell it apart from a rendering \
         change. The document is {} bytes.",
        pdf.len()
    );
}

/// The default page box, which is [`tinker_pdf::epub::DEFAULT_PAGE`]'s.
const BOOK_BOX: (f64, f64) = (432.0, 648.0);
/// A second box, and the whole point of it is that it is a different one.
const OTHER_BOOK_BOX: (f64, f64) = (600.0, 800.0);

/// Hex of a SHA-256, which three tests here want.
fn sha(bytes: &[u8]) -> String {
    tinker_pdf_crypto::sha2::sha256(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The synthesised book's digests at [`BOOK_BOX`] and [`OTHER_BOOK_BOX`] in
/// this build: its Japanese line drawn from FT-01's Source Han Sans JP where
/// the build carries the region faces (ruling 23), and its NON-BREAKING
/// HYPHEN from Noto Sans where it carries the `fallback-scripts` faces. The
/// pair with both is of a build that carries every fallback group, as
/// `fallback-fonts` does: a face is named by its slot among those the build
/// carries, and the region faces' slots are the last.
const fn book_digests() -> (&'static str, &'static str) {
    match (
        cfg!(feature = "cjk-fonts"),
        cfg!(feature = "fallback-scripts"),
    ) {
        (false, false) => (
            "9fcb5c6a427ccb7ba988e11043b2a758c934ccfdad82db3d2cbf707e4d225720",
            "8d1ab4276ae53da9edc36863d32e43a12183579016d43b8b29bf5d8afec8aeba",
        ),
        (true, false) => (
            "1f28a7d6f76eb781cd77d939b6ffd9d6a11a0215fc2205dce790ba6bae57382c",
            "285c916805c23b20b86e29c57450adadba20f8615c20dc6e7ddad8e32b5772ab",
        ),
        (false, true) => (
            "63aed095140559d278b05b73334f0afce1b4fc207243640c11c26375f9139852",
            "a5259e275b22a49eb5fd9c5091232eb42fe6d0bbf00f51ab723ca69fad740ceb",
        ),
        (true, true) => (
            "14846fe323b33b43638ed7281260da9795c5dfaac6b956eec6e1b83666c572c4",
            "d6906f255f030920d9d3707a2117e12d92d8317f41d6ea63611e681c50ca5871",
        ),
    }
}

/// The book, read and written at one page box.
#[cfg(feature = "epub")]
fn synthesise_book(page: (f64, f64)) -> (Vec<u8>, tinker_pdf::cbz::ArchiveReport) {
    let bytes = epub_book();
    let archive = tinker_pdf::cbz::open_archive(&bytes, &tinker_pdf_zip::Limits::DEFAULT)
        .expect("the book is a readable ZIP");
    let layout = tinker_pdf::epub::BookLayout {
        page,
        font_size: tinker_pdf::epub::DEFAULT_FONT_SIZE,
    };
    match tinker_pdf::epub::route(archive, &tinker_pdf::epub::Limits::DEFAULT, &layout) {
        tinker_pdf::epub::Routing::Document(pdf, report) => (pdf, report),
        tinker_pdf::epub::Routing::Refused(why) => panic!("the book was refused: {why:?}"),
        tinker_pdf::epub::Routing::NotEpub(_) => panic!("the book is an EPUB"),
        // `Routing` is `#[non_exhaustive]` and a wildcard here would swallow a
        // variant a later gap added, so it says so.
        _ => panic!("a routing this test has never seen"),
    }
}

/// **This format's own determinism question, which no earlier one had.**
///
/// *Added August 2026, with gap 31 milestone 13.* Fourteen fingerprints stood
/// in this file before the fifteenth and not one of them could ask this,
/// because in every format before EPUB the page count is a property of the
/// file. A comic's pages are its entries; a fixed document's are its
/// `FixedPage` parts; a PDF's are its page tree. **A book's are a function of
/// an argument the caller passed**, which is what
/// [`tinker_pdf::epub::DEFAULT_PAGE`]'s doc comment says in as many words.
///
/// So ruling 4 has a second half here, and it takes **three** assertions rather
/// than one:
///
/// 1. the same book at 432 x 648 is the same bytes every time and on every
///    target;
/// 2. the same book at 600 x 800 is the same bytes every time and on every
///    target;
/// 3. **and the two are not the same bytes.**
///
/// The third is the one that carries the weight, and the rule eighteen
/// milestones have found is why it is written down: *when a thing has two
/// independent consequences, a test for one of them is not a test.* A build
/// that ignored the page box entirely --- that paginated every book at the
/// default and reported the caller's numbers back unchanged --- would satisfy
/// "stable" twice over and be exactly as wrong as a build that laid the book
/// out at random. Stability is not evidence that the argument was used.
///
/// What differs is asserted in three places rather than trusted to the hash,
/// because a hash that moved for some *other* reason would let this pass while
/// the page box was still ignored: the page count (seven against six), the
/// number of cross-reference annotations the writer emitted (eight against
/// seven, because a link's target page changes with the pagination), and the
/// rendered page itself.
#[cfg(feature = "epub")]
#[test]
fn a_book_is_stable_at_each_page_box_and_the_two_boxes_differ() {
    let (first, report) = synthesise_book(BOOK_BOX);
    let (again, _) = synthesise_book(BOOK_BOX);
    let (other, other_report) = synthesise_book(OTHER_BOOK_BOX);
    let (other_again, _) = synthesise_book(OTHER_BOOK_BOX);

    // (1) and (2): each box is stable, in this process and --- through the
    // committed hashes below --- on every target.
    assert_eq!(sha(&first), sha(&again), "432 x 648 is not stable");
    assert_eq!(sha(&other), sha(&other_again), "600 x 800 is not stable");
    assert_eq!(
        sha(&first),
        book_digests().0,
        "the book at 432 x 648 is not the bytes it was"
    );
    assert_eq!(
        sha(&other),
        book_digests().1,
        "the book at 600 x 800 is not the bytes it was"
    );

    // (3): and they differ. This is the assertion a build that ignored the box
    // fails, and it is the only one here that it fails.
    assert_ne!(
        sha(&first),
        sha(&other),
        "the same book at two page boxes produced the same bytes, which means \
         the box did not reach the pagination"
    );

    // Named differences, so a failure says *what* stopped depending on the box
    // rather than only that something did.
    assert_eq!(
        (report.pages().len(), other_report.pages().len()),
        (7, 6),
        "the page count is a function of the page box"
    );
    assert_eq!(
        report.layout().map(|layout| layout.page),
        Some(BOOK_BOX),
        "the report says which box it was"
    );
    assert_eq!(
        other_report.layout().map(|layout| layout.page),
        Some(OTHER_BOOK_BOX),
        "and so does the other"
    );
    // By subtype, for the reason the needle above gives.
    let links = |pdf: &[u8]| pdf.windows(14).filter(|w| *w == b"/Subtype /Link").count();
    assert_eq!(
        (links(&first), links(&other)),
        (8, 7),
        "a cross-reference names the page its target landed on, so the writer's \
         annotation count moves with the pagination"
    );

    // **Through the facade as well**, which the injection matrix had to find.
    // Everything above goes straight to `epub::route`, and on that path the
    // caller's two numbers are already a `BookLayout`. The path a *caller*
    // takes has one more step in it — `BookLayout::sanitised`, where an
    // arbitrary pair of `f64`s becomes a usable box — and the matrix injected
    // "the caller's page width is ignored" there and **nothing above failed**:
    // a build that replaced the width with the default still produced two
    // different documents, because the height still differed. Two independent
    // consequences, and a test for one of them is not a test.
    //
    // So the page a caller is handed is asserted to be the page a caller asked
    // for, in both directions, which is the assertion that defect fails.
    for (box_, pages) in [(BOOK_BOX, 7u32), (OTHER_BOOK_BOX, 6)] {
        let document = converted(
            "a book is stable at each page box and the two boxes differ",
            Document::open_with(
                epub_book(),
                &OpenOptions::at_page(box_.0, box_.1).with_fonts(book_face()),
            )
            .expect("it opens"),
        );
        assert_eq!(
            document.page_count(),
            pages,
            "a book opened at {box_:?} paginated into {} pages",
            document.page_count()
        );
        assert_eq!(
            document.page(0).expect("a page").size(),
            box_,
            "the page a caller is handed is not the box the caller asked for"
        );
        assert_eq!(
            document
                .archive()
                .and_then(|report| report.layout())
                .map(|layout| layout.page),
            Some(box_),
            "the report a caller is handed does not say which box it was"
        );
    }

    // And the rendered page, which is the other half of ruling 4: the same
    // page **index** at two boxes is two different pages, and both are stable.
    let render = |page: (f64, f64)| {
        let fixture = Fixture {
            name: "epub",
            build: epub_book,
            open: Open::Book { page, at: 3 },
            options: RenderOptions::default,
            least_ink: 22_000,
        };
        fingerprint(&fixture)
    };
    let at_default = render(BOOK_BOX);
    assert_eq!(at_default, render(BOOK_BOX), "the render is not stable");
    let at_other = render(OTHER_BOOK_BOX);
    assert_eq!(
        at_other,
        render(OTHER_BOOK_BOX),
        "the render at the second box is not stable"
    );
    assert_ne!(
        at_default, at_other,
        "page 3 renders identically at two page boxes"
    );
}

/// A PDF of `objects`, numbered from 1 in order, with a cross-reference table,
/// so that it opens without repair and an update over it is read alone.
fn classic(objects: &[Vec<u8>]) -> Vec<u8> {
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (index, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", index + 1).as_bytes());
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    }
    let xref = out.len();
    out.extend_from_slice(
        format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
    );
    for offset in offsets {
        out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    out
}

/// A stream object's body: `dict`'s entries, its `/Length`, and `data`.
fn stream_object(dict: &str, data: &[u8]) -> Vec<u8> {
    let mut out = format!("<< {dict} /Length {} >>\nstream\n", data.len()).into_bytes();
    out.extend_from_slice(data);
    out.extend_from_slice(b"\nendstream");
    out
}

/// **The page the patched render's fingerprint is of, before its edit**
/// (P-17.7): a 200 x 120 page of a wash, a box, two diagonals and a 2 x 2
/// image, under two square annotations with appearances of their own —
/// object 5, red over `[30 20 90 70]`, its appearance object 6, and object 7,
/// a green diamond over `[110 40 170 100]`, its appearance object 8. Shapes
/// and samples only, so both builds draw it alike.
fn annotated_page() -> Vec<u8> {
    classic(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 120]\n\
          /Resources << /XObject << /Im 9 0 R >> >> /Contents 4 0 R /Annots [5 0 R 7 0 R] >>"
            .to_vec(),
        stream_object(
            "",
            b"0.95 0.9 0.6 rg 10 10 180 100 re f\n\
              0.3 0.5 0.9 rg 60 40 80 40 re f\n\
              0 0 0 RG 1.5 w 0 0 m 200 120 l S 0 120 m 200 0 l S\n\
              q 30 0 0 20 150 15 cm /Im Do Q",
        ),
        b"<< /Type /Annot /Subtype /Square /Rect [30 20 90 70] /F 4 /AP << /N 6 0 R >> >>".to_vec(),
        stream_object(
            "/Type /XObject /Subtype /Form /BBox [0 0 60 50]",
            b"0.8 0.1 0.1 rg 0 0 60 50 re f 0 0 0 RG 2 w 4 4 52 42 re S",
        ),
        b"<< /Type /Annot /Subtype /Square /Rect [110 40 170 100] /F 4 /AP << /N 8 0 R >> >>"
            .to_vec(),
        stream_object(
            "/Type /XObject /Subtype /Form /BBox [0 0 60 60]",
            b"0.1 0.6 0.2 rg 0 0 60 60 re f 0 0 1 RG 3 w 30 5 m 55 30 l 30 55 l 5 30 l h S",
        ),
        stream_object(
            "/Type /XObject /Subtype /Image /Width 2 /Height 2 /ColorSpace /DeviceRGB \
             /BitsPerComponent 8 /Filter /ASCIIHexDecode",
            b"FF000000FF000000FFFFFFFF>",
        ),
    ])
}

/// **The edit the patched render's fingerprint is of**, fixed here: the red
/// square's appearance redrawn blue where it is, the green diamond moved 30 pt
/// left and 15 pt down onto the square's corner, and a purple square, its
/// appearance synthesized, added over `[140 10 190 50]` — a recolouring, a
/// move and an addition, every kind of rectangle a patch is made of.
fn edit_annotations(editor: &mut tinker_pdf::DocumentEditor, document: &Document) {
    use tinker_pdf::{Dict, ObjRef, Object};
    use tinker_pdf_cos::{annot, Name, Rect, StreamData};

    let look = ObjRef::new(6, 0);
    let mut dict = Dict::new();
    if let Some(Object::Stream(stream)) = editor.get(look) {
        for (key, value) in stream.dict.iter() {
            if *key != Name::LENGTH {
                dict.insert(*key, value.clone());
            }
        }
    }
    editor.put_stream(
        look,
        StreamData {
            dict,
            data: b"0.1 0.2 0.9 rg 0 0 60 50 re f 1 1 1 RG 2 w 4 4 52 42 re S".to_vec(),
        },
    );

    let diamond = ObjRef::new(7, 0);
    if let Some(Object::Dict(mut dict)) = editor.get(diamond) {
        dict.insert(
            editor.intern(b"Rect"),
            Object::Array(
                [80.0, 25.0, 140.0, 85.0]
                    .into_iter()
                    .map(Object::Real)
                    .collect(),
            ),
        );
        editor.put(diamond, Object::Dict(dict));
    }

    let square = annot::square(
        document.cos(),
        Rect {
            x0: 140.0,
            y0: 10.0,
            x1: 190.0,
            y1: 50.0,
        },
        annot::Color {
            r: 0.5,
            g: 0.0,
            b: 0.5,
        },
        3.0,
    );
    editor.add_annotation(0, square).expect("the page is there");
}

/// The committed fingerprint of [`annotated_page`] after [`edit_annotations`],
/// rendered at the default options, as [`hashed`] hashes a page (P-17.7).
///
/// A run's output, recorded from `cargo test` on the first target it runs
/// on, which prints the value to paste, and held there on every other.
const PATCHED_PAGE: &str = "4441f6706d68f7f544ece82f938d1e5fa4c6668601657884c8efd7b1691688cc";

/// **A patched render reproduces the edited page's fingerprint** (P-17.7).
/// [`annotated_page`], edited by [`edit_annotations`] and appended
/// (`write::append`), is rendered both ways: patched over its render before
/// the edit by the rectangle the edit changed (`Appended::patch`), and whole.
/// The patch takes the page rather than rendering it whole, and both bitmaps
/// hash to the one committed fingerprint, on every target.
#[test]
fn a_patched_render_reproduces_the_edited_pages_fingerprint() {
    use tinker_pdf::write::{append, AppendOptions};

    let original = annotated_page();
    let document = Document::open(original.clone()).expect("it opens");
    let options = RenderOptions::default();
    let mut previous = document.page(0).expect("a page").render(&options);
    assert!(previous.warnings.is_empty(), "{:?}", previous.warnings);

    let mut editor = document.editor();
    edit_annotations(&mut editor, &document);
    let appended = append(&document, &editor, &AppendOptions::default()).expect("it appends");
    written_support::rewritten(
        "the patched page's update",
        original.clone(),
        [&original[..], &appended.update[..]].concat(),
    );
    let patch = appended
        .patch(0, &mut previous, &options)
        .expect("the edited page");
    assert_eq!(patch.fallback, None, "the page is patched, not drawn whole");
    let region = patch.region.expect("the edit changed pixels");
    assert!(
        u64::from(region.width) * u64::from(region.height) < 200 * 120,
        "{region:?} is less than the page"
    );
    let whole = appended
        .document
        .page(0)
        .expect("the edited page")
        .render(&options);

    // The wash alone paints 18 000 of the page's 24 000 pixels.
    let fixture = Fixture {
        name: "patched",
        build: annotated_page,
        open: Open::Closed,
        options: RenderOptions::default,
        least_ink: 9_000,
    };
    let (patched, full) = (hashed(&fixture, &previous), hashed(&fixture, &whole));
    assert_eq!(patched, full, "the patch is the full render after the edit");
    assert_eq!(
        full, PATCHED_PAGE,
        "the edited page does not render to its committed fingerprint. If two \
         targets disagree, this is a determinism bug; if this is a deliberate \
         rendering change, compare the page first, then paste:\n\n\
         const PATCHED_PAGE: &str = \"{full}\";\n"
    );
}

mod embed_support;

/// The two rewrites `the_rewritten_document_with_embedded_faces_is_the_same_bytes_on_every_target`
/// hashes, each document's SHA-256 in hex and the two joined, hashed again.
const EMBEDDED_REWRITE: &str = "044b9ec32e4ee70bf01b798a286ca29232703341ff249e77b4afd35b7f6e7275";

/// **The bytes a save that embeds missing fonts writes** (FT-12.3,
/// `docs/design/font-embedding.md`): a standard-14 page and an unembedded
/// TrueType page, each drawn through the same synthetic provider face and
/// saved with `SaveOptions::embed` asking for it.
///
/// The pass writes a program cut from a face, a descriptor computed from the
/// face's tables, `/Widths` from the standard metrics and a subset tag hashed
/// from the cut, none of which a render sees all of: a descriptor's numbers,
/// an unreferenced object or the order objects are allocated in draw the same
/// page. So the written bytes have a claim of their own, as the synthesised
/// document's have. The provider is the host's in both builds, so the bytes
/// are one value in a default build and a `bundled-fonts` one.
#[test]
fn the_rewritten_document_with_embedded_faces_is_the_same_bytes_on_every_target() {
    use tinker_pdf::write::{save, SaveOptions};
    use tinker_pdf::FontEmbedding;

    let face = embed_support::sans();
    let provider = embed_support::provider(face.truetype());
    let mut joined = Vec::new();
    for source in [
        embed_support::standard_page("Hello World"),
        embed_support::truetype_page(&face, "Hello World"),
    ] {
        let document = Document::open(source.clone())
            .expect("it opens")
            .with_fonts(Arc::clone(&provider));
        let mut editor = document.editor();
        let saved = save(
            &mut editor,
            &SaveOptions {
                embed: FontEmbedding::Embed(Arc::clone(&provider)),
                ..SaveOptions::default()
            },
        );
        // The documents this hash is about, asserted rather than assumed: one
        // face embedded in each, and nothing left.
        let report = saved.embedded.clone().expect("the pass was asked for");
        assert_eq!(report.embedded.len(), 1, "{report:?}");
        assert!(report.left.is_empty(), "{report:?}");
        written_support::rewritten("a rewrite with an embedded face", &source, &saved.bytes);
        joined.extend_from_slice(sha(&saved.bytes).as_bytes());
    }
    let hash = sha(&joined);
    assert_eq!(
        hash, EMBEDDED_REWRITE,
        "the rewrite with embedded faces is not the bytes it was. If two targets \
         disagree, this is a determinism bug; if the pass changed on purpose, \
         read the documents first, then paste:\n\n\
         const EMBEDDED_REWRITE: &str = \"{hash}\";\n"
    );
}

/// What `builder` writes, held to the validate-on-save helper as a document
/// this engine wrote from nothing it did not write.
#[track_caller]
fn built(label: &str, builder: tinker_pdf::DocumentBuilder) -> Vec<u8> {
    let bytes = builder.finish();
    written_support::authored(label, &bytes);
    bytes
}

/// `document`, and what `Document::open` synthesised for it held to the
/// validate-on-save helper. A PDF is opened, not written, and is handed back
/// as it is.
#[track_caller]
fn converted(label: &str, document: tinker_pdf::Document) -> tinker_pdf::Document {
    if document.archive().is_some() {
        written_support::synthesised(label, document)
    } else {
        document
    }
}

// ---- document search (FT-21.2) ---------------------------------------------

/// What `document_search_is_stable_across_targets` hashes: every hit of its
/// searches, recorded from the first target it runs on, which prints the
/// line to paste, and held on every other.
const DOCUMENT_SEARCH: &str = "7d36cf2bb2595304efd62b78336978ac79022250a62727cb8014033db58ba212";

/// The document the search fingerprint reads: Helvetica lines over three
/// pages, a phrase and a hyphenated word broken across a page break, two
/// blocks on a page, overlapping occurrences and accented words.
fn searched_document() -> Document {
    let pages: [&[&[&str]]; 3] = [
        &[
            &["The quick brown fox jumps", "over the lazy dog, and a"],
            &["second paragraph runs on to the page-"],
        ],
        &[
            &[
                r"break, where R\351sum\351 and resume",
                "meet a a a a and abab abab",
            ],
            &["concat cat category, then the end"],
        ],
        &[&["of the text, and a hyphen-", "ation to close"]],
    ];
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F0", b"Helvetica");
    for blocks in pages {
        let mut content = String::from("BT /F0 11 Tf ");
        let mut y = 760.0;
        for block in blocks {
            for line in *block {
                content.push_str(&format!("1 0 0 1 36 {y} Tm ({line}) Tj "));
                y -= 13.0;
            }
            y -= 50.0;
        }
        content.push_str("ET");
        builder.add_page(612.0, 792.0, |page| page.raw(content.as_bytes()));
    }
    Document::open(built("the document search fingerprint", builder)).expect("it opens")
}

/// **A document search finds the same hits on every target** (FT-21.2,
/// `docs/design/document-search.md`): every hit of a dozen needles under
/// each keep- option and the page search's options, forwards — its pages,
/// each quad's corners by their bits, its text and the text around it —
/// hashed. Each search's hits backwards are asserted to be its hits forwards
/// in reverse before anything is hashed, and the searches together are held
/// to find hits across a page break and inside one line, so a search that
/// stops finding fails here rather than becoming the new pin.
#[test]
fn document_search_is_stable_across_targets() {
    use tinker_pdf::{DocumentSearchOptions, HitPlace, SearchOptions, SearchPosition};

    let doc = searched_document();
    let base = DocumentSearchOptions::default();
    let every = [
        base.clone(),
        DocumentSearchOptions {
            keep_lines: true,
            ..base.clone()
        },
        DocumentSearchOptions {
            keep_paragraphs: true,
            ..base.clone()
        },
        DocumentSearchOptions {
            keep_hyphens: true,
            ..base.clone()
        },
        DocumentSearchOptions {
            search: SearchOptions {
                whole_word: true,
                diacritic_insensitive: true,
                ..SearchOptions::default()
            },
            ..base.clone()
        },
        DocumentSearchOptions {
            search: SearchOptions {
                case_sensitive: true,
                ..SearchOptions::default()
            },
            ..base.clone()
        },
    ];
    let needles = [
        "the",
        "a a",
        "abab",
        "cat",
        "resume",
        "r\u{e9}sum\u{e9}",
        "page break",
        "pagebreak",
        "hyphenation",
        "and a second",
        "end of the",
        "dog, and",
    ];
    let mut answers = Vec::new();
    let (mut across, mut within) = (0usize, 0usize);
    for options in &every {
        for needle in needles {
            let forwards: Vec<_> = doc.search(needle, options).collect();
            let mut search = doc.search(needle, options);
            search.seek(SearchPosition::end());
            let mut backwards = Vec::new();
            while let Some(hit) = search.previous() {
                backwards.push(hit);
            }
            backwards.reverse();
            assert_eq!(backwards, forwards, "{needle:?} under {options:?}");

            answers.extend_from_slice(needle.as_bytes());
            answers.push(0);
            answers.extend_from_slice(&(forwards.len() as u64).to_be_bytes());
            for hit in &forwards {
                let HitPlace::Pages(pages) = &hit.place else {
                    panic!("a page hit");
                };
                if pages.len() > 1 {
                    across += 1;
                } else {
                    within += 1;
                }
                for page in pages {
                    answers.extend_from_slice(&page.page.to_be_bytes());
                    for quad in &page.quads {
                        for (x, y) in [quad.ul, quad.ur, quad.ll, quad.lr] {
                            answers.extend_from_slice(&x.to_bits().to_be_bytes());
                            answers.extend_from_slice(&y.to_bits().to_be_bytes());
                        }
                    }
                }
                for text in [&hit.text, &hit.before, &hit.after] {
                    answers.extend_from_slice(text.as_bytes());
                    answers.push(0);
                }
            }
        }
    }
    assert!(across >= 6, "hits across a page break: {across}");
    assert!(within >= 40, "hits inside a page: {within}");
    let hash = sha(&answers);
    assert_eq!(
        hash, DOCUMENT_SEARCH,
        "the document search's hits are not the ones they were. If two targets \
         disagree, this is a determinism bug; if the search changed on purpose, \
         read its hits first, then paste:\n\n\
         const DOCUMENT_SEARCH: &str = \"{hash}\";\n"
    );
}

// ---- word boxes (FT-24.5) -----------------------------------------------------

/// What `word_box_formats_are_stable_across_targets` hashes: the five word-box
/// formats of its pages and its model, recorded from the first target it runs
/// on, which prints the line to paste, and held on every other.
const WORD_BOX_FORMATS: &str = "87d49d9a5f6ff2989033c65303962fee275d6ace9611737dee2e0ad8d32c3f8d";

/// The pages the word-box fingerprint reads, built here so the `wasm32-wasip1`
/// leg needs no file: a face synthesised to cover what they draw and
/// `DocumentBuilder::glyph_run`, so the default and `bundled-fonts` builds
/// read the same text — a left-to-right page with a line turned thirty
/// degrees, a right-to-left line drawn in visual order, and the first page
/// again under `/Rotate 90` and a crop box.
fn word_box_document() -> Document {
    use tinker_pdf_cos::build::{Glyph, PlacedGlyph};
    let face = epub_support::typeface::Face::new(
        "Word Box Fingerprint",
        "Tabcdefghijklmnopqrstuvwxyz (),.!0123456789\u{5E9}\u{5DC}\u{5D5}\u{5DD}\u{5E2}",
    );
    let program = face.build();
    let (sin, cos) = (0.5, 0.75f64.sqrt());
    let latin: [(&str, [f64; 6]); 3] = [
        ("The (quick) fox, jumps!", [1.0, 0.0, 0.0, 1.0, 30.0, 250.0]),
        ("over 43.5 dogs.", [1.0, 0.0, 0.0, 1.0, 30.0, 225.0]),
        ("turned, words!", [cos, sin, -sin, cos, 60.0, 60.0]),
    ];
    let hebrew: String = "\u{5E9}\u{5DC}\u{5D5}\u{5DD} \u{5E2}\u{5D5}\u{5DC}\u{5DD}."
        .chars()
        .rev()
        .collect();
    let right_to_left = [(hebrew.as_str(), [1.0, 0.0, 0.0, 1.0, 40.0, 150.0])];
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_cid_font(b"F0", b"WordBoxFingerprint", &program));
    assert!(builder.set_info(b"CreationDate", "D:20260102030405Z"));
    for runs in [&latin[..], &right_to_left[..], &latin[..]] {
        let mut content = Vec::new();
        for (drawn, matrix) in runs {
            let texts: Vec<String> = drawn.chars().map(String::from).collect();
            let glyphs: Vec<PlacedGlyph<'_>> = drawn
                .chars()
                .zip(texts.iter())
                .enumerate()
                .map(|(i, (ch, text))| PlacedGlyph {
                    glyph: Glyph {
                        id: face.glyph_of(ch).expect("the face covers the page"),
                        text,
                    },
                    x: i as f64 * 10.0,
                    rise: 0.0,
                })
                .collect();
            assert!(builder.glyph_run(&mut content, b"F0", 20.0, *matrix, &glyphs));
        }
        builder.add_page(400.0, 300.0, |page| page.raw(&content));
    }
    let bytes = built("the word-box fingerprint's pages", builder);
    let document = Document::open(bytes.clone()).expect("it opens");
    let mut editor = document.editor();
    assert!(editor.rotate_page(2, 90), "the third page turns");
    assert!(
        editor.set_crop_box(2, 10.0, 20.0, 390.0, 290.0),
        "and crops"
    );
    let saved = editor.save(&tinker_pdf::WriteOptions::default());
    written_support::rewritten("the word-box fingerprint's turned page", &bytes, &saved);
    Document::open(saved).expect("the edited pages open")
}

/// The model a recogniser fills that the word-box fingerprint writes too: a
/// block of two paragraphs, a turned word, confidences in range, past it and
/// not a number, an image name and a page with nothing on it.
fn word_box_model() -> tinker_pdf::WordBoxes {
    use tinker_pdf::{
        LineDirection, Quad, WordBlock, WordBox, WordBoxes, WordLine, WordPage, WordParagraph,
    };
    let rect = tinker_pdf_content::word_boxes::upright;
    let word = |text: &str, quad: Quad, confidence: Option<f32>| WordBox {
        text: text.to_owned(),
        quad,
        confidence,
    };
    let turned = Quad {
        ul: (100.0, 150.0),
        ur: (180.0, 110.0),
        ll: (110.0, 170.0),
        lr: (190.0, 130.0),
    };
    WordBoxes {
        pages: vec![
            WordPage {
                index: 0,
                width: 640,
                height: 500,
                resolution: 300.0,
                image: Some("scan-1.png".to_owned()),
                blocks: vec![WordBlock {
                    quad: rect(61.0, 41.0, 574.0, 413.0),
                    paragraphs: vec![
                        WordParagraph {
                            quad: rect(61.0, 41.0, 574.0, 180.0),
                            lines: vec![
                                WordLine {
                                    quad: rect(65.0, 41.0, 515.0, 71.0),
                                    direction: LineDirection::LeftToRight,
                                    words: vec![
                                        word("The", rect(65.0, 41.0, 111.0, 61.0), Some(96.063)),
                                        word(
                                            "(quick)",
                                            rect(128.4, 42.2, 217.6, 66.9),
                                            Some(140.0),
                                        ),
                                    ],
                                },
                                WordLine {
                                    quad: turned,
                                    direction: LineDirection::LeftToRight,
                                    words: vec![word("turned", turned, Some(f32::NAN))],
                                },
                            ],
                        },
                        WordParagraph {
                            quad: rect(61.0, 200.0, 640.0, 500.0),
                            lines: vec![WordLine {
                                quad: rect(61.0, 400.0, 640.0, 500.0),
                                direction: LineDirection::RightToLeft,
                                words: vec![word(
                                    "\u{5E9}\u{5DC}\u{5D5}\u{5DD}",
                                    rect(600.5, 480.2, 660.0, 520.0),
                                    None,
                                )],
                            }],
                        },
                    ],
                }],
            },
            WordPage {
                index: 4,
                width: 100,
                height: 100,
                resolution: 72.0,
                image: None,
                blocks: Vec::new(),
            },
        ],
        created: Some("2026-01-02T03:04:05Z".to_owned()),
        modified: None,
    }
}

/// **The five word-box formats are the same bytes on every target** (FT-24,
/// `docs/design/word-boxes.md`): TSV, bbox HTML, hOCR, ALTO and each page's
/// PAGE XML, written for a left-to-right page with a turned line, a
/// right-to-left page and a page under `/Rotate 90` and a crop box at 72 and
/// 144 dpi, and for a model filled with no page, hashed together. Each box is
/// arithmetic on a page's quads and `textangle` the engine's own `atan2`, so a
/// last-place difference between targets is another hash. Before it hashes,
/// it holds the pages to have words in each format, a turned line's
/// `textangle` and polygons, and a right-to-left line, so pages that stop
/// reading fail rather than become the pin.
#[test]
fn word_box_formats_are_stable_across_targets() {
    use tinker_pdf::{WordBoxOptions, WordBoxes};

    let document = word_box_document();
    let mut written: Vec<(String, WordBoxes)> = [72.0, 144.0]
        .into_iter()
        .map(|resolution| {
            (
                format!("{resolution} dpi"),
                document.word_boxes(&WordBoxOptions::at_dpi(resolution)),
            )
        })
        .collect();
    written.push(("the model".to_owned(), word_box_model()));
    let mut answers = Vec::new();
    for (label, boxes) in &written {
        let words: usize = boxes
            .pages
            .iter()
            .flat_map(|page| &page.blocks)
            .flat_map(|block| &block.paragraphs)
            .flat_map(|paragraph| &paragraph.lines)
            .map(|line| line.words.len())
            .sum();
        assert!(words >= 4, "{label}: {words} words");
        let alto = boxes.alto().expect("pages");
        let hocr = boxes.hocr();
        assert!(hocr.contains("; textangle "), "{label}: a turned line");
        assert!(
            alto.contains("<Shape><Polygon POINTS=\""),
            "{label}: a polygon"
        );
        assert!(
            alto.contains(" BASEDIRECTION=\"rtl\""),
            "{label}: a right-to-left line"
        );
        let mut formats = vec![boxes.tsv(), boxes.bbox_html(), hocr, alto];
        formats.extend(boxes.page_xml());
        assert_eq!(formats.len(), 4 + boxes.pages.len());
        answers.extend_from_slice(label.as_bytes());
        answers.push(0);
        for format in formats {
            answers.extend_from_slice(&(format.len() as u64).to_be_bytes());
            answers.extend_from_slice(format.as_bytes());
        }
    }
    let hash = sha(&answers);
    assert_eq!(
        hash, WORD_BOX_FORMATS,
        "the word-box formats are not the bytes they were. If two targets \
         disagree, this is a determinism bug; if a writer changed on purpose, \
         read its output first, then paste:\n\n\
         const WORD_BOX_FORMATS: &str = \"{hash}\";\n"
    );
}

// ---- the extraction options (FT-17.13) -----------------------------------------

/// What `extraction_options_are_stable_across_targets` hashes: its page's JSON
/// with every option on, in logical and in content order, recorded from the
/// first target it runs on, which prints the line to paste, and held on every
/// other.
const EXTRACTION_OPTIONS: &str = "a6e05399212211b7b5aaeb9872cfb27be0e6b68a58f4784a91b6d31472b42f3c";

/// The character whose glyph the options' page draws and maps to no text: one
/// whose glyph stands past the codes a base encoding names, which a composite
/// font's code otherwise reads as.
const UNMAPPED: char = '\u{416}';

/// One glyph of the options' page: the character whose glyph the face draws,
/// the text it stands for, and how far past the last glyph's advance it
/// stands, in thousandths of an em.
type Drawn = (char, &'static str, i32);

/// The page the extraction-options fingerprint reads, built here so the
/// `wasm32-wasip1` leg needs no file: [`measured_face`], whose glyphs' boxes
/// are fractions of an em, embedded whole as a composite font, drawing on a
/// page whose crop box is inset what each option reads otherwise. A paragraph
/// holds a glyph spelling two letters and one spelling U+FB02, a no-break
/// space, a gap no space is drawn in and a line two operators draw; a second,
/// at the same leading, opens on an indented line holding a glyph an
/// `/ActualText` replaces and goes on to one whose code maps to nothing; and
/// below them stand a Hebrew line drawn as the eye sees it, a word across the
/// crop box's right edge, and an image turned and skewed.
fn options_document() -> Document {
    use tinker_pdf_cos::build::{Glyph, ImageData, PlacedGlyph, StatedGlyphs};

    const SIZE: f64 = 10.0;
    let program = measured_face();
    let face = tinker_pdf_font::Sfnt::parse(&program).expect("the committed face parses");
    let spelled = |text: &'static str| -> Vec<Drawn> {
        text.char_indices()
            .map(|(at, c)| (c, &text[at..at + c.len_utf8()], 0))
            .collect()
    };
    // Each operator's glyphs, where its first stands, and the glyphs of it an
    // `/ActualText` replaces.
    type Shown = (
        Vec<Drawn>,
        (f64, f64),
        Option<(std::ops::Range<usize>, &'static str)>,
    );
    let shown: [Shown; 9] = [
        (
            [
                spelled("The "),
                vec![('\u{FB01}', "fi", 0)],
                spelled("rst "),
                vec![('\u{FB02}', "\u{FB02}", 0)],
                spelled("oor"),
            ]
            .concat(),
            (40.0, 160.0),
            None,
        ),
        (
            [
                spelled("runs"),
                vec![('\u{A0}', "\u{A0}", 0)],
                spelled("on"),
                vec![('w', "w", 300)],
                spelled("ide"),
            ]
            .concat(),
            (40.0, 148.0),
            None,
        ),
        (spelled("and "), (40.0, 136.0), None),
        (spelled("ends."), (57.5, 136.0), None),
        (spelled("Stated x"), (60.0, 124.0), Some((7..8, "st"))),
        (
            [spelled("unmapped "), vec![(UNMAPPED, "", 0)]].concat(),
            (40.0, 112.0),
            None,
        ),
        (spelled("again"), (40.0, 100.0), None),
        (
            spelled("\u{5DD}\u{5D5}\u{5DC}\u{5E9} \u{5DD}\u{5DC}\u{5D5}\u{5E2}"),
            (40.0, 72.0),
            None,
        ),
        (spelled("Overflowing"), (250.0, 44.0), None),
    ];

    let mut builder = DocumentBuilder::new();
    assert!(builder.add_cid_font(b"F0", b"OptionsFingerprint", &program));
    assert!(builder.set_info(b"CreationDate", "D:20260102030405Z"));
    builder.set_subset_fonts(false);
    let mut content = Vec::new();
    for (glyphs, (x, y), stated) in &shown {
        let mut pen = 0.0;
        let placed: Vec<PlacedGlyph<'_>> = glyphs
            .iter()
            .map(|&(drawn, text, gap)| {
                let id = face.glyph_for_char(drawn).expect("the face draws it");
                let at = pen + f64::from(gap) * SIZE / 1000.0;
                let advance = f64::from(face.advance(id).expect("an advance"));
                pen = at + advance * SIZE / f64::from(face.units_per_em);
                PlacedGlyph {
                    glyph: Glyph { id, text },
                    x: at,
                    rise: 0.0,
                }
            })
            .collect();
        let stated: Vec<StatedGlyphs<'_>> = stated
            .iter()
            .map(|(glyphs, text)| StatedGlyphs {
                glyphs: glyphs.clone(),
                text,
            })
            .collect();
        assert!(builder.glyph_run_stated(
            &mut content,
            b"F0",
            SIZE,
            [1.0, 0.0, 0.0, 1.0, *x, *y],
            &placed,
            &stated
        ));
    }
    content.extend_from_slice(b"q 24 6 -5 18 200 60 cm /Im0 Do Q\n");
    assert!(builder.add_image(
        b"Im0",
        &ImageData::Gray8 {
            width: 2,
            height: 2,
            data: b"abcd",
        }
    ));
    builder.add_page(300.0, 200.0, |page| {
        page.set_crop_box(20.0, 20.0, 280.0, 180.0);
        page.raw(&content);
    });
    Document::open(built("the options fingerprint's page", builder)).expect("it opens")
}

/// **The extraction options read alike on every target** (FT-17.13,
/// `docs/design/extraction-options.md`): the JSON of a page read with every
/// option on — unmapped codes as their glyphs, outline boxes, ligatures split,
/// white space normalised, `/ActualText` ignored, spaces inserted, the text
/// clipped to the crop box and blocks cut at an indent, spans kept unmerged
/// and images written — in logical and in content order, hashed. A box is the
/// face's outline through the glyph's transform, a letter's a share of its
/// ligature's, so the arithmetic is in the bytes. Before it hashes, it holds
/// the page to read as drawn and every option to be at work in it: the JSON
/// with any one of them off is another.
#[test]
fn extraction_options_are_stable_across_targets() {
    use tinker_pdf::{
        CharBoxes, TextClip, TextFormat, TextOptions, TextWriter, Unmapped, WriterOptions,
    };

    let document = options_document();
    let page = document.page(0).expect("a page");
    let images = page.image_blocks();
    let read = |options: &TextOptions, writer: WriterOptions| {
        let mut writer = TextWriter::with_options(TextFormat::Json, writer);
        writer.page_with_images(&page.text_frame(), &page.text_with(options), &images);
        writer.finish()
    };
    let every = TextOptions {
        unmapped: Unmapped::Glyph,
        boxes: CharBoxes::Outline,
        split_ligatures: true,
        normalize_whitespace: true,
        ignore_actual_text: true,
        insert_spaces: true,
        clip: TextClip::CropBox,
        indent_breaks: true,
        ..TextOptions::default()
    };
    let both = WriterOptions {
        unmerged_spans: true,
        image_blocks: true,
    };
    let written = read(&every, both);
    let glyph = tinker_pdf_font::Sfnt::parse(&measured_face())
        .and_then(|face| face.glyph_for_char(UNMAPPED))
        .expect("the face draws it");
    assert!(glyph > 0xFF, "past the codes a base encoding names");
    let fallback = char::from_u32(0x10_0000 + u32::from(glyph)).expect("a private-use character");
    assert_eq!(
        page.text_with(&every).plain_text(),
        format!(
            "The first floor\nruns on wide\nand ends.\nStated x\nunmapped {fallback}\nagain\n\
             \u{5E2}\u{5D5}\u{5DC}\u{5DD} \u{5E9}\u{5DC}\u{5D5}\u{5DD}\nOverflo\n"
        ),
        "the page under every option"
    );
    assert_eq!(
        page.text().plain_text(),
        "The first \u{FB02}oor\nruns\u{A0}onwide\nand ends.\nStated st\nunmapped \nagain\n\
         \u{5E2}\u{5D5}\u{5DC}\u{5DD} \u{5E9}\u{5DC}\u{5D5}\u{5DD}\nOverflowing\n",
        "the page under none"
    );

    let in_content_order = read(
        &TextOptions {
            content_order: true,
            ..every
        },
        both,
    );
    for (off, options, writer) in [
        (
            "unmapped",
            TextOptions {
                unmapped: Unmapped::Drop,
                ..every
            },
            both,
        ),
        (
            "boxes",
            TextOptions {
                boxes: CharBoxes::EmBox,
                ..every
            },
            both,
        ),
        (
            "split_ligatures",
            TextOptions {
                split_ligatures: false,
                ..every
            },
            both,
        ),
        (
            "normalize_whitespace",
            TextOptions {
                normalize_whitespace: false,
                ..every
            },
            both,
        ),
        (
            "ignore_actual_text",
            TextOptions {
                ignore_actual_text: false,
                ..every
            },
            both,
        ),
        (
            "insert_spaces",
            TextOptions {
                insert_spaces: false,
                ..every
            },
            both,
        ),
        (
            "clip",
            TextOptions {
                clip: TextClip::None,
                ..every
            },
            both,
        ),
        (
            "indent_breaks",
            TextOptions {
                indent_breaks: false,
                ..every
            },
            both,
        ),
        (
            "unmerged_spans",
            every,
            WriterOptions {
                unmerged_spans: false,
                ..both
            },
        ),
        (
            "image_blocks",
            every,
            WriterOptions {
                image_blocks: false,
                ..both
            },
        ),
    ] {
        assert_ne!(read(&options, writer), written, "`{off}` off reads alike");
    }
    assert_ne!(in_content_order, written, "the Hebrew line's two orders");

    let hash = sha(&[written, in_content_order].concat().into_bytes());
    assert_eq!(
        hash, EXTRACTION_OPTIONS,
        "the page read under every extraction option is not the JSON it was. If \
         two targets disagree, this is a determinism bug; if an option or the \
         writer changed on purpose, read its output first, then paste:\n\n\
         const EXTRACTION_OPTIONS: &str = \"{hash}\";\n"
    );
}

// ---- the text model (FT-18.12) -------------------------------------------------

/// What `the_text_model_is_stable_across_targets` hashes: its pages' models
/// as JSON, recorded from the first target it runs on, which prints the line
/// to paste, and held on every other.
const TEXT_MODEL: &str = "a974033c2f44a173e9adef03e2618ef37433c561d44aa8315826ccce20224727";

/// **The text model is the same JSON on every target** (FT-18.12,
/// `docs/design/structured-text.md`): `text_support`'s page of every character
/// flag and every kind of vector block, its model written as JSON with spaces
/// inserted, as it stands and turned thirty degrees at three quarters of its
/// size, so that each rule, fill and stroke is measured in a line's own frame.
/// Before anything is hashed, the page as it stands is held to carry every
/// flag of a character and of a block, an inserted space and a block set
/// left, and turned to carry each as often, but that a turned rectangle is no
/// clip a glyph can be outside of: what it cuts is of unknown clip.
#[test]
fn the_text_model_is_stable_across_targets() {
    use text_support::{every_field_page, CHAR_NAMES, VECTOR_NAMES};
    use tinker_pdf::{Alignment, CharFlags, ModelOptions, TextFormat, TextModel, TextOptions};

    let options = ModelOptions {
        text: TextOptions {
            insert_spaces: true,
            ..TextOptions::default()
        },
        ..ModelOptions::default()
    };
    let model = |matrix: Option<&str>| {
        Document::open(every_field_page(true, matrix))
            .expect("the page opens")
            .text_model(0..1, &options)
    };
    let standing = model(None);
    let turned = model(Some("0.649519 0.375 -0.375 0.649519 130 -20"));

    // How many characters and how many vector blocks carry each flag, and
    // how many spaces were inserted.
    let counts = |model: &TextModel| {
        let page = &model.pages[0];
        let chars: Vec<_> = page
            .text
            .lines()
            .iter()
            .flat_map(|line| line.chars.iter())
            .collect();
        let of_chars = CHAR_NAMES.map(|(flag, name)| {
            let carry = chars.iter().filter(|c| c.flags.contains(flag)).count();
            (flag, name, carry)
        });
        let of_vectors = VECTOR_NAMES.map(|(flag, name)| {
            let carry = page.vectors.iter().filter(|v| v.flags.contains(flag));
            (name, carry.count())
        });
        let inserted = chars.iter().filter(|c| c.inserted).count();
        (of_chars, of_vectors, inserted)
    };
    let (chars, vectors, inserted) = counts(&standing);
    for (_, name, carry) in chars {
        assert!(carry > 0, "no character is {name}");
    }
    for (name, carry) in vectors {
        assert!(carry > 0, "no vector block is {name}");
    }
    assert!(inserted > 0, "no space was inserted");
    let (turned_chars, turned_vectors, turned_inserted) = counts(&turned);
    let clip = [CharFlags::CLIPPED, CharFlags::CLIP_UNKNOWN];
    for ((flag, name, carry), (_, _, turned)) in chars.into_iter().zip(turned_chars) {
        if clip.contains(&flag) {
            assert_ne!(turned, carry, "characters {name}, turned and standing");
        } else {
            assert_eq!(turned, carry, "characters {name}, turned and standing");
        }
    }
    assert_eq!(turned_vectors, vectors, "the vector blocks' flags, turned");
    assert_eq!(turned_inserted, inserted);
    for model in [&standing, &turned] {
        let blocks = model.pages[0].text.blocks();
        assert!(
            blocks.iter().any(|b| b.align == Some(Alignment::Left)),
            "a block set left"
        );
    }

    let json = [&standing, &turned].map(|model| model.write(TextFormat::Json));
    let hash = sha(json.concat().as_bytes());
    assert_eq!(
        hash, TEXT_MODEL,
        "the text model's JSON is not what it was. If two targets disagree, \
         this is a determinism bug; if a flag, a rule or the writer changed on \
         purpose, read its output first, then paste:\n\n\
         const TEXT_MODEL: &str = \"{hash}\";\n"
    );
}

// ---- layout text (FT-19.8) -----------------------------------------------------

/// What `layout_text_is_stable_across_targets` hashes: its document's layout
/// text in every encoding and mode, recorded from the first target it runs
/// on, which prints the line to paste, and held on every other.
const LAYOUT_TEXT: &str = "5a3e7aa633870be7d2340e2bfd5f7c7b4b0f37d2483d3d0b8317ce132fb3fd47";

/// The characters the layout fingerprint writes that an encoding may lack: an
/// accented letter, two ligatures, a superscript, an ellipsis, a fraction, a
/// no-break space, letters with strokes, a sharp s, quotation marks, a dash
/// and guillemets, each with a replacement in the transliteration tables; and
/// a check mark, a Cyrillic letter and the euro sign, with none.
const LACKED: &str = "a\u{E9}\u{151}\u{FB01}\u{153}\u{B2}\u{2026}\u{BD}\u{A0}\u{141}\u{F8}\u{DF}\
                      \u{2018}\u{201C}\u{2014}\u{AB}\u{2713}\u{416}\u{20AC}";

/// The document the layout fingerprint lays out, built here so the
/// `wasm32-wasip1` leg needs no file: a page of a heading, two columns and a
/// table in standard-14 Helvetica, whose advances make the pitch a median and
/// each column a rounding, under a watermark across it; a page of a
/// synthesised face drawing [`LACKED`], a Hebrew line as the eye sees it, wide
/// characters among narrow ones and a line running up the page; and a page
/// with nothing on it.
fn layout_document() -> Document {
    use tinker_pdf_cos::build::{Glyph, PlacedGlyph};

    let hebrew = "\u{5DD}\u{5D5}\u{5DC}\u{5E9} \u{5DD}\u{5DC}\u{5D5}\u{5E2}";
    let wide = "\u{4E2D}\u{6587} ab \u{65E5}\u{672C}";
    let covers: String = [LACKED, hebrew, wide, "upthepage"].concat();
    let face = epub_support::typeface::Face::new("Layout Fingerprint", &covers);
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F0", b"Helvetica");
    assert!(builder.add_cid_font(b"F1", b"LayoutFingerprint", &face.build()));
    assert!(builder.set_info(b"CreationDate", "D:20260102030405Z"));

    let mut columns = String::from("BT /F0 14 Tf 50 780 Td (Two columns and a table) Tj ET\n");
    for (at, (left, right)) in [
        ("The left column runs on", "and the right one beside it,"),
        ("at its own leading, each", "their lines' baselines a third"),
        ("line of it shorter or", "of a point apart, so each row"),
        ("longer than the last.", "of the grid holds two lines."),
    ]
    .iter()
    .enumerate()
    {
        let y = 750.0 - 11.5 * at as f64;
        columns.push_str(&format!(
            "BT /F0 9 Tf 50 {y} Td ({left}) Tj ET BT /F0 9 Tf 310.5 {} Td ({right}) Tj ET\n",
            y - 1.0 / 3.0
        ));
    }
    for (at, cells) in [
        ["Item", "Count", "Price"],
        ["Bolts", "1 200", "0.07"],
        ["Washers", "36", "11.45"],
    ]
    .iter()
    .enumerate()
    {
        let y = 660.0 - 13.7 * at as f64;
        for (cell, x) in cells.iter().zip([61.3, 187.9, 254.6]) {
            columns.push_str(&format!("BT /F0 10 Tf {x} {y} Td ({cell}) Tj ET\n"));
        }
    }
    columns.push_str(
        "BT /F0 60 Tf 0.70710678 0.70710678 -0.70710678 0.70710678 150 250 Tm (DRAFT) Tj ET\n",
    );
    builder.add_page(595.0, 842.0, |page| page.raw(columns.as_bytes()));

    let mut content = Vec::new();
    for (drawn, matrix) in [
        (LACKED, [1.0, 0.0, 0.0, 1.0, 40.0, 780.0]),
        (hebrew, [1.0, 0.0, 0.0, 1.0, 40.0, 750.0]),
        (wide, [1.0, 0.0, 0.0, 1.0, 40.0, 720.0]),
        ("upthepage", [0.0, 1.0, -1.0, 0.0, 400.0, 600.0]),
    ] {
        let texts: Vec<String> = drawn.chars().map(String::from).collect();
        let glyphs: Vec<PlacedGlyph<'_>> = drawn
            .chars()
            .zip(&texts)
            .enumerate()
            .map(|(at, (c, text))| PlacedGlyph {
                glyph: Glyph {
                    id: face.glyph_of(c).expect("the face covers the page"),
                    text,
                },
                x: 6.0 * at as f64,
                rise: 0.0,
            })
            .collect();
        assert!(builder.glyph_run(&mut content, b"F1", 12.0, matrix, &glyphs));
    }
    builder.add_page(595.0, 842.0, |page| page.raw(&content));
    builder.add_page(595.0, 842.0, |_| {});
    Document::open(built("the layout fingerprint's pages", builder)).expect("it opens")
}

/// **Layout text is the same bytes on every target** (FT-19.8,
/// `docs/design/layout-text.md`): the layout text of [`layout_document`]'s
/// pages in UTF-8, both UTF-16 byte orders and each of the Encoding Standard's
/// single-byte and multi-byte encodings, transliterated and not, as a grid at
/// the pages' own pitch and leading, as one at a pitch and a leading given in
/// fractions with the watermark dropped and lines ended by CR LF, and in the
/// order the stream drew, all hashed with their counts of what each encoding
/// lacked. Before it hashes, it holds the UTF-16 to spell the UTF-8's text,
/// every encoding of less than Unicode to lack characters the tables replace
/// and some characters no table does, and the three layouts to be three texts.
#[test]
fn layout_text_is_stable_across_targets() {
    use tinker_pdf::{
        LayoutMode, LayoutOptions, LineEnding, MultiByte, PageBreak, SingleByte, TextEncoding,
    };

    let document = layout_document();
    let grid = LayoutOptions::default();
    let layouts = [
        ("grid", grid),
        (
            "fixed grid",
            LayoutOptions {
                pitch: Some(5.3),
                leading: Some(11.7),
                drop_diagonal: true,
                line_ending: LineEnding::CrLf,
                ..grid
            },
        ),
        (
            "raw",
            LayoutOptions {
                mode: LayoutMode::Raw,
                line_ending: LineEnding::Cr,
                page_break: PageBreak::None,
                ..grid
            },
        ),
    ];
    let encodings = [
        TextEncoding::Utf8,
        TextEncoding::Utf16Le,
        TextEncoding::Utf16Be,
    ]
    .into_iter()
    .chain(SingleByte::ALL.map(TextEncoding::SingleByte))
    .chain(MultiByte::ALL.map(TextEncoding::MultiByte));

    let mut answers = Vec::new();
    let mut texts = Vec::new();
    let (mut replaced, mut lacked) = (0usize, 0usize);
    for encoding in encodings {
        for (label, layout) in layouts {
            for transliterate in [true, false] {
                let laid = document.layout_text(
                    0..document.page_count(),
                    &LayoutOptions {
                        encoding,
                        transliterate,
                        ..layout
                    },
                );
                let name = encoding.name();
                assert!(laid.warnings.is_empty(), "{name}, {label}: {laid:?}");
                assert!(
                    laid.bytes.len() > 300,
                    "{name}, {label}: {}",
                    laid.bytes.len()
                );
                match encoding {
                    TextEncoding::Utf8 => {
                        let text = String::from_utf8(laid.bytes.clone()).expect("UTF-8");
                        texts.push(text);
                    }
                    TextEncoding::Utf16Le | TextEncoding::Utf16Be => {
                        let unit = |pair: &[u8]| match encoding {
                            TextEncoding::Utf16Le => u16::from_le_bytes([pair[0], pair[1]]),
                            _ => u16::from_be_bytes([pair[0], pair[1]]),
                        };
                        let units: Vec<u16> = laid.bytes.chunks_exact(2).map(unit).collect();
                        let text = String::from_utf16(&units).expect("UTF-16");
                        let spelled = text.strip_prefix('\u{FEFF}').expect("its mark");
                        assert!(texts.iter().any(|utf8| utf8 == spelled), "{name}, {label}");
                    }
                    // The one of these that encodes all of Unicode.
                    TextEncoding::MultiByte(MultiByte::Gb18030) => {
                        assert_eq!((laid.transliterated, laid.unencodable), (0, 0), "{label}");
                    }
                    TextEncoding::SingleByte(_) | TextEncoding::MultiByte(_) => {
                        replaced += laid.transliterated;
                        lacked += laid.unencodable;
                        assert_eq!(laid.transliterated > 0, transliterate, "{name}, {label}");
                    }
                }
                answers.extend_from_slice(format!("{name}\0{label}\0{transliterate}\0").as_bytes());
                for count in [laid.transliterated, laid.unencodable, laid.bytes.len()] {
                    answers.extend_from_slice(&(count as u64).to_be_bytes());
                }
                answers.extend_from_slice(&laid.bytes);
            }
        }
    }
    assert!(replaced > 500, "{replaced} characters transliterated");
    assert!(lacked > 500, "{lacked} characters written as `?`");
    texts.dedup();
    assert_eq!(texts.len(), layouts.len(), "three layouts, three texts");
    let has = |text: &str| {
        texts
            .iter()
            .map(|laid| laid.contains(text))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        has("The left column runs on   "),
        [true, true, false],
        "the grids keep the columns apart"
    );
    assert_eq!(has("DRAFT"), [false, false, true], "one stands on a line");

    let hash = sha(&answers);
    assert_eq!(
        hash, LAYOUT_TEXT,
        "the layout text is not the bytes it was. If two targets disagree, \
         this is a determinism bug; if the grid, an encoding or a table \
         changed on purpose, read its text first, then paste:\n\n\
         const LAYOUT_TEXT: &str = \"{hash}\";\n"
    );
}

// ---- link annotations from detected links (FT-36.2) ----------------------------

/// What `created_links_are_the_same_bytes_on_every_target` hashes: the saved
/// file, recorded from the first target it runs on, which prints the line to
/// paste, and held on every other.
const CREATED_LINKS: &str = "313af4b7d8d36f80d0c7bef0a6c184a07be3345db1f8d538399a1a8850b59c7c";

/// The page the link fingerprint reads, built here so the `wasm32-wasip1` leg
/// needs no file: lines drawn through a face synthesised to cover them, so a
/// default build and a `bundled-fonts` one read the same text — a URL with a
/// scheme, one from `www.`, an address after `mailto:`, a URL wrapped after a
/// `/`, a line turned thirty degrees, and a URL whose host is not ASCII.
fn linked_page() -> Vec<u8> {
    use tinker_pdf_cos::build::{Glyph, PlacedGlyph};
    let lines = [
        "See https://example.com/docs/guide.html today.",
        "Or www.example.org/start, mailto:bob@example.org",
        "The archive is at https://archive.example.com/2024/",
        "annual/summary.pdf, then",
        "turned https://example.net/up here",
        "and https://b\u{fc}cher.example/katalog too.",
    ];
    let covers: String = lines.concat();
    let face = epub_support::typeface::Face::new("Link Fingerprint", &covers);
    let program = face.build();
    let (sin, cos) = (0.5, 0.75f64.sqrt());
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_cid_font(b"F0", b"LinkFingerprint", &program));
    let mut content = Vec::new();
    for (at, line) in lines.iter().enumerate() {
        let matrix = if at == 4 {
            [cos, sin, -sin, cos, 60.0, 120.0]
        } else {
            [1.0, 0.0, 0.0, 1.0, 30.0, 760.0 - 14.0 * at as f64]
        };
        let texts: Vec<String> = line.chars().map(String::from).collect();
        let glyphs: Vec<PlacedGlyph<'_>> = line
            .chars()
            .zip(texts.iter())
            .enumerate()
            .map(|(i, (ch, text))| PlacedGlyph {
                glyph: Glyph {
                    id: face.glyph_of(ch).expect("the face covers the page"),
                    text,
                },
                x: i as f64 * 6.0,
                rise: 0.0,
            })
            .collect();
        assert!(builder.glyph_run(&mut content, b"F0", 12.0, matrix, &glyphs));
    }
    builder.add_page(612.0, 792.0, |page| page.raw(&content));
    built("the link fingerprint's page", builder)
}

/// **The links written from a page's detected links are the same bytes on
/// every target** (FT-36.2): the page's detected links written as link
/// annotations through the editor (`tinker_pdf::create_links`) and saved, the
/// file held to the validate-on-save helper and its SHA-256 pinned — each
/// annotation's `/Rect`, its `/QuadPoints`, a turned line's among them, and its
/// `/URI` action. Before it hashes, it holds six links to be written, the one
/// whose host is not ASCII to the URI RFC 3987 maps it to, so a page that stops
/// finding its links fails rather than becoming the pin.
#[test]
fn created_links_are_the_same_bytes_on_every_target() {
    use tinker_pdf::{create_links, Action, LinkOutcome};

    let input = linked_page();
    let document = Document::open(input.clone()).expect("it opens");
    let links = document.page(0).expect("the page").detected_links();
    let mut editor = document.editor();
    let outcomes = create_links(&mut editor, 0, &links).expect("the page");
    let written = outcomes
        .iter()
        .filter(|outcome| matches!(outcome, LinkOutcome::Created(_)))
        .count();
    assert_eq!((written, links.len()), (6, 6), "{links:?} {outcomes:?}");
    let saved = editor.save(&tinker_pdf::WriteOptions::default());
    let read = written_support::rewritten("the link fingerprint's links", &input, &saved);
    let read = read.page(0).expect("the page").links();
    let mapped = b"https://b%C3%BCcher.example/katalog".to_vec();
    assert!(read
        .iter()
        .any(|link| link.target == Some(Action::Uri(mapped.clone()))));
    let hash = sha(&saved);
    assert_eq!(
        hash, CREATED_LINKS,
        "the written links are not the bytes they were. If two targets \
         disagree, this is a determinism bug; if the writer changed on purpose, \
         read the document first, then paste:\n\n\
         const CREATED_LINKS: &str = \"{hash}\";\n"
    );
}

// ---- an edited page (ED-01.18) -------------------------------------------------

/// What [`edited_page`] edits, an object to a line but the runs, four of one
/// text object. All of it stands in a space turned and scaled, so that a matrix
/// an edit asks for is solved for against numbers no decimal is exact for.
const TO_EDIT: &str = "0.97 0.11 -0.11 0.97 14.5 3.25 cm
0.95 0.9 0.6 rg 5 5 270 170 re f
0.1 0.1 0.6 rg 20 130 50 30 re f
0.7 0.2 0.1 rg 90 125 44 30 re f
0 0.4 0.3 rg 0.3 0 0.4 RG 3 w 150 125 44 30 re B
2.5 w 20 110 m 120 90 l 190 112 l S
0 g BT /F0 22 Tf 0.5 Tc 20 55 Td (nodes ) Tj (one ) Tj (dec ) Tj (so) Tj ET
q 40 0 0 30 215 125 cm /Im0 Do Q
q 1.1 0 0 1.1 185 2 cm /Fm0 Do Q
0.9 0.6 0.1 rg 60 80 70 35 re f";

/// **A page with one edit of each kind made to it** (ED-01.18,
/// `docs/design/page-objects.md`), rewritten: of [`TO_EDIT`]'s objects one is
/// removed, one drawn under another matrix, one filled and stroked in other
/// colours, one dashed, one blended and one drawn earlier; of its runs one shows
/// other text, one is drawn under another matrix and one in another font; a
/// caller's operators and a copy of an object are drawn on it; and what its form
/// draws is recoloured and given other text.
///
/// Before it hands the document back it reads each edit's object from it, so one
/// that lost an edit fails rather than becoming the pin. Its text is set in the
/// face it embeds, so a default build and a `bundled-fonts` one write the same
/// bytes.
fn edited_page() -> Vec<u8> {
    use tinker_pdf::page_objects::{
        self, Edit, Inserted, ObjectColor, ObjectId, ObjectKind, PageObject, TextRun,
    };
    use tinker_pdf::{BlendMode, FormXObject, Glyph, ImageData, WriteOptions};

    const TURNED: [f64; 6] = [0.76, -0.27, 0.27, 0.76, -5.1, 62.7];
    const LIFTED: [f64; 6] = [0.9, 0.2, -0.2, 0.9, 30.3, 21.9];
    const COPIED: [f64; 6] = [0.6, 0.15, -0.15, 0.6, 172.4, 14.6];
    const BLUE: ObjectColor = ObjectColor::Rgb([0.2, 0.3, 0.9]);
    const LIME: ObjectColor = ObjectColor::Rgb([0.8, 0.85, 0.1]);
    const PLUM: ObjectColor = ObjectColor::Cmyk([0.1, 0.8, 0.0, 0.2]);

    let mut builder = DocumentBuilder::new();
    builder.set_subset_fonts(false);
    assert!(builder.add_embedded_font(b"F0", b"Curvy", &curvy_font()));
    assert!(builder.add_cid_font(b"C0", b"CurvyCid", &curvy_font()));
    let image = ImageData::Rgb8 {
        width: 2,
        height: 2,
        data: &[255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 0],
    };
    assert!(builder.add_image(b"Im0", &image));
    let form = FormXObject {
        bbox: [0.0, 0.0, 90.0, 50.0],
        matrix: None,
        group: None,
        content: b"0 0.5 0 rg 5 5 40 22 re f BT /F0 14 Tf 5 33 Td (codes) Tj ET",
    };
    assert!(builder.add_form(b"Fm0", &form));
    // The composite face draws one run of its own, whose text is what gives it
    // the codes another run is written in.
    let codes: Vec<Glyph<'_>> = (1..)
        .zip(["n", "o", "d", "e", "s", "c", " "])
        .map(|(id, text)| Glyph { id, text })
        .collect();
    builder.add_page(300.0, 200.0, |page| {
        page.raw(TO_EDIT.as_bytes());
        assert!(page.glyphs(b"C0", 13.0, 20.0, 15.0, &codes));
    });
    let input = built("the page to edit", builder);

    let mut editor = Document::open(input.clone()).expect("it opens").editor();
    let page = page_objects::read(&editor, 0).expect("it reads");
    let form = ObjectId::from(10);
    let copy = page.copy(&3.into()).expect("it is there").under(COPIED);
    let edits = [
        Edit::Remove { object: 1.into() },
        Edit::Matrix {
            object: 2.into(),
            matrix: TURNED,
        },
        Edit::Fill {
            object: 3.into(),
            color: LIME,
        },
        Edit::Stroke {
            object: 3.into(),
            color: PLUM,
        },
        Edit::Dash {
            object: 4.into(),
            dashes: vec![7.0, 2.5],
            phase: 1.5,
        },
        Edit::Text {
            object: 5.into(),
            text: "second ".to_string(),
        },
        Edit::Matrix {
            object: 6.into(),
            matrix: LIFTED,
        },
        Edit::Font {
            object: 7.into(),
            font: b"C0".to_vec(),
            size: Some(17.0),
        },
        Edit::Blend {
            object: 9.into(),
            mode: BlendMode::Multiply,
        },
        Edit::Fill {
            object: form.child(0),
            color: BLUE,
        },
        Edit::Text {
            object: form.child(1),
            text: "seeds".to_string(),
        },
        Edit::Move {
            object: 11.into(),
            before: 3.into(),
        },
        Edit::Insert {
            before: 4.into(),
            content: Inserted::Operators(
                b"0.2 0.6 0.9 rg 230 88 m 285 90 l 256 117 l h f".to_vec(),
            ),
        },
        Edit::Insert {
            before: 12.into(),
            content: Inserted::Object(copy),
        },
    ];
    page_objects::apply(&mut editor, &page, &edits).expect("the edits are made");
    let saved = editor.save(&WriteOptions::default());
    written_support::rewritten("the edited page", &input, &saved);

    // Each edit's object, read back from the file.
    let editor = Document::open(saved.clone()).expect("it reopens").editor();
    let read = page_objects::read(&editor, 0).expect("it reads");
    let (was, is) = (page.objects(), read.objects());
    let [wash, turned, moved, painted, drawn, dashed, rest @ ..] = is else {
        panic!("14 objects, not {}", is.len());
    };
    let [second, lifted, other, last, blended, form, copied, codes] = rest else {
        panic!("14 objects, not {}", is.len());
    };
    let run = |object: &PageObject| -> TextRun {
        match &object.kind {
            ObjectKind::Text(run) => (**run).clone(),
            other => panic!("a run, not {other:?}"),
        }
    };
    // A `cm` takes a matrix as near as its six numbers can be written.
    let under = |object: &PageObject, asked: [f64; 6]| {
        let mut pairs = object.matrix.iter().zip(asked);
        pairs.all(|(is, asked)| (is - asked).abs() < 1e-12)
    };
    assert_eq!(wash, &was[0]);
    assert!(under(turned, TURNED), "{turned:?}");
    assert_eq!(turned.fill, was[2].fill);
    assert!(under(moved, was[11].matrix), "{moved:?}");
    assert_eq!((&moved.kind, &moved.fill), (&was[11].kind, &was[11].fill));
    assert_eq!((&painted.fill.color, &painted.stroke.color), (&LIME, &PLUM));
    assert_eq!(drawn.fill.color, ObjectColor::Rgb([0.2, 0.6, 0.9]));
    assert_eq!(dashed.line.dashes, [7.0, 2.5]);
    assert_eq!(dashed.line.dash_phase, 1.5);
    assert_eq!(run(second).text, "second ");
    assert!(under(lifted, LIFTED), "{lifted:?}");
    assert_eq!(run(lifted).text, "one ");
    let other = run(other);
    assert_eq!((other.text.as_str(), other.size), ("dec ", 17.0));
    assert_eq!(other.font.name.as_deref(), Some(&b"C0"[..]));
    assert_eq!(run(last).glyphs, run(&was[8]).glyphs, "where it was");
    assert_eq!(blended.blend, BlendMode::Multiply);
    let ObjectKind::Form { children, .. } = &form.kind else {
        panic!("a form, not {:?}", form.kind);
    };
    assert_eq!(children.len(), 2);
    assert_eq!(children[0].fill.color, BLUE);
    assert_eq!(run(&children[1]).text, "seeds");
    assert!(under(copied, COPIED), "{copied:?}");
    assert_eq!(copied.fill, was[3].fill);
    assert_eq!(codes, &was[12]);
    saved
}

/// What `an_edited_document_is_the_same_bytes_on_every_target` hashes: the
/// saved file, recorded from the first target it runs on, which prints the line
/// to paste, and held on every other.
const EDITED_DOCUMENT: &str = "ef897347735541f0a10d60aa01278237aa50d30e969f4e6f64b9505523418adf";

/// **An edited document is the same bytes on every target** (ED-01.18): the page
/// [`edited_page`] edits and rewrites, by the SHA-256 of its file. A render sees
/// where a matrix puts an object, to a pixel; the file holds every number the
/// edits computed to its last place — the `cm` solved for each matrix asked for,
/// the text matrix a run set apart is put back by, the displacement that takes up
/// a change of advance — and what each edit's operators are written as. The page
/// is among the render fingerprints too, as `edited`.
#[test]
fn an_edited_document_is_the_same_bytes_on_every_target() {
    let hash = sha(&edited_page());
    assert_eq!(
        hash, EDITED_DOCUMENT,
        "the edited document is not the bytes it was. If two targets disagree, \
         this is a determinism bug; if what an edit writes changed on purpose, \
         read the content first, then paste:\n\n\
         const EDITED_DOCUMENT: &str = \"{hash}\";\n"
    );
}

/// The content of a template: a name and a mark on one line, a sum on another, turned,
/// spaced, narrowed and raised, and a place on a third, in another face.
const TEMPLATE: &str = "BT /F0 14 Tf 20 165 Td (Dear ) Tj ({na) Tj (me}, your {mark}) Tj ET
BT /F0 11 Tf 0.3 Tc 1.7 Tw 91 Tz 2 Ts 0.98 0.17 -0.17 0.98 30 90 Tm
(In all {the whole sum} due) Tj ET
0 Tc 0 Tw 100 Tz 0 Ts
BT /F1 12 Tf 20 40 Td (Sent from {place}.) Tj ET";

/// **A page with its placeholders replaced** (ED-03.3 and ED-02.6,
/// `docs/design/page-objects.md`), saved: [`TEMPLATE`]'s and one in each of two columns,
/// set in faces cut to what they show, given values those have no glyph for. The Greek
/// ones are gained from the whole of Liberation Sans where they are set in that, on a
/// line and down a column, and shown in it where they are set in Liberation Serif; an
/// Arabic one is shown in Noto Sans Arabic. Both faces are handed over, so a default
/// build and a `bundled-fonts` one write the same bytes. And a character of private use,
/// which no face has, is shown by its name.
///
/// Before it hands the document back it reads each value from it, so one that lost
/// a value fails rather than becoming the pin.
fn replaced_page() -> Vec<u8> {
    use tinker_pdf::page_objects::{self, FaceWarning, ObjectId, Placeholder, PlaceholderAlign};
    use tinker_pdf::{FontMetrics, Glyph, Object, WriteOptions};
    use tinker_pdf_cos::{Name, Resolve};

    let whole = hinted_face();
    let other = include_bytes!("../../tinker-pdf-font/data/liberation/LiberationSerif-Regular.ttf");
    let arabic = tinker_pdf_font::woff::decode(
        include_bytes!(
            "../../tinker-pdf-font-fallback-scripts/data/noto/NotoSansArabic-Regular.woff2"
        ),
        1 << 22,
    );
    let arabic = arabic.expect("the face unpacks");
    let [name, sum, column, mark, place] = [
        "\u{391}\u{3B8}\u{3AE}\u{3BD}\u{3B1}",
        "\u{627}\u{644}\u{633}\u{644}\u{627}\u{645}",
        "\u{3A9}\u{3B4}\u{3AE}",
        "\u{E001}",
        "\u{3A0}\u{3AC}\u{3C4}\u{3C1}\u{3B1}",
    ];

    let mut builder = DocumentBuilder::new();
    assert!(builder.add_embedded_font(b"F0", b"LiberationSans", &whole));
    assert!(builder.add_embedded_font(b"F1", b"LiberationSerif", other));
    assert!(builder.add_cid_font(b"C0", b"LiberationSans", &whole));
    assert!(builder.add_cid_font(b"C1", b"LiberationSerif", other));
    let glyphs = |face: &[u8]| -> Vec<Glyph<'static>> {
        let sfnt = tinker_pdf_font::Sfnt::parse(face).expect("the face reads");
        let shown = "of {down} on".split_inclusive(|_: char| true);
        let shown = shown.map(|text| Glyph {
            id: text
                .chars()
                .next()
                .and_then(|c| sfnt.glyph_for_char(c))
                .expect("a glyph for it"),
            text,
        });
        shown.collect()
    };
    builder.add_page(300.0, 200.0, |page| {
        page.raw(TEMPLATE.as_bytes());
        assert!(page.glyphs(b"C0", 13.0, 270.0, 185.0, &glyphs(&whole)));
        assert!(page.glyphs(b"C1", 13.0, 240.0, 185.0, &glyphs(other)));
    });
    let input = built("the template", builder);

    let mut editor = Document::open(input.clone()).expect("it opens").editor();
    // The builder writes no font that goes down a column (9.7.5.2).
    let page = editor.page_ref(0).expect("the page");
    let resources = editor.page_resources(page).expect("its resources");
    let fonts = editor.resolve_key(&resources, Name::FONT);
    for name in [b"C0", b"C1"] {
        let font = fonts
            .as_dict()
            .and_then(|fonts| fonts.get_ref(editor.intern(name)));
        let font = font.expect("the composite font");
        let Some(Object::Dict(mut dict)) = editor.get(font) else {
            panic!("a font is a dictionary");
        };
        let down = Object::Name(editor.intern(b"Identity-V"));
        dict.insert(editor.intern(b"Encoding"), down);
        editor.put(font, Object::Dict(dict));
    }

    let page = page_objects::read(&editor, 0).expect("it reads");
    let placeholders = [
        Placeholder::new("{name}", name).aligned(PlaceholderAlign::Center),
        Placeholder::new("{the whole sum}", sum).aligned(PlaceholderAlign::Right),
        Placeholder::new("{down}", column),
        Placeholder::new("{mark}", mark),
        Placeholder::new("{place}", place),
    ];
    let faces =
        [whole, arabic].map(|face| FontMetrics::from_bytes(face).expect("the face measures"));
    let made = page_objects::replace_placeholders(&mut editor, &page, &placeholders, &faces);
    let made = made.expect("the values are shown");
    let shown_in = |object: usize, text: &str, face: &str| FaceWarning::Fallback {
        object: ObjectId::from(object),
        text: text.to_string(),
        face: face.to_string(),
    };
    let unseen = FaceWarning::NotDrawn {
        object: ObjectId::from(2),
        text: mark.to_string(),
    };
    assert_eq!(
        made.warnings,
        [
            unseen,
            shown_in(3, sum, "NotoSansArabic-Regular"),
            shown_in(4, place, "LiberationSans"),
            shown_in(6, column, "LiberationSans"),
        ]
    );
    let saved = editor.save(&WriteOptions::default());
    written_support::rewritten("the page replaced", &input, &saved);

    let text = Document::open(saved.clone()).expect("it reopens");
    let text = text.page(0).expect("a page").text().plain_text();
    for line in [
        format!("Dear {name}, your {mark}"),
        format!("In all {sum} due"),
        format!("Sent from {place}."),
    ] {
        assert!(text.contains(&line), "{line}: {text}");
    }
    let columns = text.matches(&*format!("of {column} on")).count();
    assert_eq!(columns, 2, "{text}");
    saved
}

/// What `a_replaced_page_is_the_same_bytes_on_every_target` hashes: the saved file,
/// recorded from the first target it runs on, which prints the line to paste, and
/// held on every other.
const REPLACED_PAGE: &str = "1541f40b53a16c91ba6856b8533a183ead951a204bc730f2cea3cf2b92bfeb71";

/// **A page with its placeholders replaced is the same bytes on every target**
/// (ED-03.3 and ED-02.6): [`replaced_page`], by the SHA-256 of its file, which holds what
/// places each value to its last digit — the number a `TJ` begins it with where it is
/// held to an edge or the middle, those that have a glyph stand where the shaper has it,
/// the displacement after it, the metrics a glyph goes down a column by —, the subset
/// and the widths of each font made for it, and each program that gains glyphs with what
/// its font then says of them.
#[test]
fn a_replaced_page_is_the_same_bytes_on_every_target() {
    let hash = sha(&replaced_page());
    assert_eq!(
        hash, REPLACED_PAGE,
        "the page replaced is not the bytes it was. If two targets disagree, \
         this is a determinism bug; if what an edit writes changed on purpose, \
         read the content first, then paste:\n\n\
         const REPLACED_PAGE: &str = \"{hash}\";\n"
    );
}

/// The lines of a paragraph that fills 200 points, and how much wider than the font has
/// them the spaces of each are for that.
const FILLED: [(&str, &str); 3] = [
    ("0.434", "The sum was paid on the day that it fell due,"),
    ("2.5822", "and the receipt for it was sent by post to"),
    ("0", "the address in the letter."),
];

/// Those of one from right to left, a capital letter standing for one of Hebrew, as UAX #9
/// writes its examples.
const FROM_THE_RIGHT: [&str; 3] = ["THE SUM WAS PAID", "BY post ON A DAY", "IN MAY"];

/// **A page whose paragraphs were given other texts** (ED-02,
/// `docs/design/text-editing.md`), saved: one that fills its box on lines turned, one from
/// right to left with a word of Latin in it, one down columns and one of a line, each in a
/// face cut to what it shows. Each but the last takes a line more in the area given for it:
/// the first has its spaces shared out anew and gains a Greek letter from the whole of
/// Liberation Sans; the second has its words shown by other runs than they were, for a reader
/// to have the text whole; and the third is broken over its columns anew. The last, in
/// Liberation Serif, is shown in Liberation Sans where it lacks a character. The one face is
/// handed over, so a default build and a `bundled-fonts` one write the same bytes.
///
/// Before it hands the document back it reads each text from it, so one that lost a text
/// fails rather than becoming the pin.
fn reworded_page() -> Vec<u8> {
    use tinker_pdf::page_objects::{self, FaceWarning, ParagraphEdit};
    use tinker_pdf::{FontMetrics, Glyph, Object, Quad, WriteOptions, WritingMode};
    use tinker_pdf_cos::{Name, Resolve};

    let whole = hinted_face();
    let other = include_bytes!("../../tinker-pdf-font/data/liberation/LiberationSerif-Regular.ttf");
    let hebrew = |text: &str| -> String {
        let letter = |c: char| match c {
            'A'..='Z' => char::from_u32(0x5D0 + (c as u32 - 'A' as u32)).expect("a letter"),
            c => c,
        };
        text.chars().map(letter).collect()
    };
    // The words of a line from the last to the first, each of Hebrew the same way.
    let drawn = |line: &str| -> String {
        let words = line.split(' ').rev().map(|word| match word.is_ascii() {
            true => word.to_owned(),
            false => word.chars().rev().collect(),
        });
        words.collect::<Vec<String>>().join(" ")
    };

    let mut builder = DocumentBuilder::new();
    assert!(builder.add_embedded_font(b"F0", b"LiberationSans", &whole));
    assert!(builder.add_embedded_font(b"F1", b"LiberationSerif", other));
    assert!(builder.add_cid_font(b"C0", b"LiberationSans", &whole));
    assert!(builder.add_cid_font(b"C1", b"LiberationSerif", other));
    // From `x`, or to there where the text ends at it.
    let glyphs = |page: &mut tinker_pdf::PageBuilder, font: &[u8], text: &str, x, y, ends| {
        let face = if font == b"C0" { &whole[..] } else { other };
        let face = FontMetrics::from_bytes(face.to_vec()).expect("the face measures");
        let shown = text.split_inclusive(|_: char| true).map(|text| Glyph {
            id: text
                .chars()
                .next()
                .and_then(|c| face.glyph_for_char(c))
                .expect("a glyph for it"),
            text,
        });
        let shown: Vec<Glyph<'_>> = shown.collect();
        let wide = shown.iter().map(|glyph| face.advance_at(glyph.id, 10.0));
        let wide: Option<f64> = wide.sum();
        let from = if ends { x - wide.expect("widths") } else { x };
        assert!(page.glyphs(font, 10.0, from, y, &shown));
    };
    builder.add_page(400.0, 300.0, |page| {
        page.tagged(b"P", |page| {
            page.raw(b"q 0.98 0.17 -0.17 0.98 40 240 cm");
            for (line, (spaces, text)) in FILLED.iter().enumerate() {
                page.raw(format!("{spaces} Tw").as_bytes());
                page.text(b"F0", 10.0, 0.0, -14.0 * line as f64, text);
            }
            page.raw(b"0 Tw Q");
        });
        page.tagged(b"P", |page| {
            for (line, text) in FROM_THE_RIGHT.iter().enumerate() {
                let text = drawn(&hebrew(text));
                glyphs(page, b"C0", &text, 380.0, 130.0 - 14.0 * line as f64, true);
            }
        });
        page.tagged(b"P", |page| {
            glyphs(page, b"C1", "each word", 250.0, 150.0, false);
            glyphs(page, b"C1", "of a line", 234.0, 150.0, false);
        });
        page.tagged(b"P", |page| {
            page.text(b"F1", 12.0, 40.0, 30.0, "Sent from the office on Monday.");
        });
    });
    let input = built("the letter", builder);

    let mut editor = Document::open(input.clone()).expect("it opens").editor();
    // The builder writes no font that goes down a column (9.7.5.2).
    let page = editor.page_ref(0).expect("the page");
    let resources = editor.page_resources(page).expect("its resources");
    let fonts = editor.resolve_key(&resources, Name::FONT);
    let font = fonts
        .as_dict()
        .and_then(|fonts| fonts.get_ref(editor.intern(b"C1")));
    let font = font.expect("the composite font");
    let Some(Object::Dict(mut dict)) = editor.get(font) else {
        panic!("a font is a dictionary");
    };
    let down = Object::Name(editor.intern(b"Identity-V"));
    dict.insert(editor.intern(b"Encoding"), down);
    editor.put(font, Object::Dict(dict));

    let texts = [
        "The whole of the sum (\u{3BB}) was paid on the day that it fell due, and the receipt \
         for it was sent by registered post to the address in the letter."
            .to_owned(),
        hebrew("THE WHOLE SUM WAS PAID BY registered post ON A DAY IN MAY"),
        "each new word of a line".to_owned(),
        "Sent from \u{3A0}\u{3AC}\u{3C4}\u{3C1}\u{3B1} on Monday.".to_owned(),
    ];
    let page = page_objects::read(&editor, 0).expect("it reads");
    let held = ["paid on the day", &hebrew("WAS PAID"), "each", "office"];
    let edits = held.iter().zip(&texts);
    let edits = edits.map(|(held, text)| ParagraphEdit::holding(*held, &**text));
    let mut edits: Vec<ParagraphEdit> = edits.collect();
    // Room for a line more of each but the last.
    for (edit, paragraph) in edits.iter_mut().zip(page.paragraphs()).take(3) {
        let Quad { ul, ur, ll, lr } = paragraph.area;
        let is_down = paragraph.wmode == WritingMode::Vertical;
        let (from, to) = if is_down { (ur, ul) } else { (ul, ll) };
        let on = |(x, y): (f64, f64)| (x + 0.7 * (to.0 - from.0), y + 0.7 * (to.1 - from.1));
        let (ul, lr) = if is_down { (on(ul), lr) } else { (ul, on(lr)) };
        let ll = on(ll);
        edit.area = Some(Quad { ul, ur, ll, lr });
    }
    let face = FontMetrics::from_bytes(whole).expect("the face measures");
    let made = page_objects::edit_paragraphs(&mut editor, &page, &edits, &[face]);
    let made = made.expect("the texts are shown");
    let [FaceWarning::Fallback { text, face, .. }] = &made.warnings[..] else {
        panic!("one is shown in another face: {:?}", made.warnings);
    };
    assert_eq!(
        (&**text, &**face),
        ("\u{3A0}\u{3AC}\u{3C4}\u{3C1}\u{3B1}", "LiberationSans")
    );
    let saved = editor.save(&WriteOptions::default());
    written_support::rewritten("the paragraphs reworded", &input, &saved);

    let again = Document::open(saved.clone()).expect("it reopens");
    let page = page_objects::read(&again.editor(), 0).expect("it reads");
    let read = page.paragraphs().iter().map(|paragraph| &*paragraph.text);
    assert_eq!(read.collect::<Vec<&str>>(), texts);
    let text = again.page(0).expect("a page").text().plain_text();
    let lines: Vec<&str> = text.lines().map(str::trim_end).collect();
    assert_eq!(lines.join(" "), texts.join(" "));
    assert_eq!(lines.len(), 12, "{lines:?}");
    saved
}

/// What `an_edited_paragraph_is_the_same_bytes_on_every_target` hashes: the saved file,
/// recorded from the first target it runs on, which prints the line to paste, and held on
/// every other.
const REWORDED_PAGE: &str = "8c40a9254ff537f63111134b8a4855c71a1504b371d9df8e5ef95fc88989c6ba";

/// **An edited paragraph is the same bytes on every target** (ED-02.16a): the page
/// [`reworded_page`] makes, by the SHA-256 of its file. The file holds every number the
/// layout computed to its last place: where each line is broken, what each space of a
/// filled one takes of what is left, the text matrix of each word on a turned line and of
/// each glyph down a column, and which run shows which word; and the programs that gained
/// glyphs, with what their fonts say of those.
#[test]
fn an_edited_paragraph_is_the_same_bytes_on_every_target() {
    let hash = sha(&reworded_page());
    assert_eq!(
        hash, REWORDED_PAGE,
        "the reworded page is not the bytes it was. If two targets disagree, this is a \
         determinism bug; if what an edit writes changed on purpose, read the content first, \
         then paste:\n\n\
         const REWORDED_PAGE: &str = \"{hash}\";\n"
    );
}

// ---- an annotation's text (FT-27.3) --------------------------------------------

/// What `annotation_text_is_stable_across_targets` hashes: the text of every
/// annotation of the subtype fixture page, recorded from the first target it
/// runs on, which prints the line to paste, and held on every other.
const ANNOTATION_TEXT: &str = "7680a2d7ae9a6062d7ffc084ee768a727580142e15df0c3488ce35accc9acf56";

/// **An annotation's text is the same bytes on every target** (FT-27.3): for
/// every annotation of the subtype fixture page FT-27.1's tests read
/// (`annotation_support`), in `/Annots` order, `Page::annotation_text`'s
/// answer written by `TextWriter` as JSON in the page's text frame — each
/// character with its flags (`docs/design/structured-text.md`, "The format")
/// — or the reason it is not drawn, hashed together to a committed value. Each
/// character's box, origin and size is arithmetic on the appearance's matrix,
/// 12.5.5's fit and Helvetica's standard widths, the AFM tables every build
/// compiles in, so a default build and a `bundled-fonts` one write the same
/// bytes. Before it hashes, it holds every drawn annotation to read the text
/// its appearance writes, the pop-up and the hidden one to be refused, and
/// the two-state one to read its `/AS` state, so a page that stops reading
/// fails rather than becoming the pin.
#[test]
fn annotation_text_is_stable_across_targets() {
    use annotation_support::{page_of_every_kind, HIDDEN, MARKED, POPUP, STATES, SUBTYPES};
    use tinker_pdf::{RenderPartError, TextFormat, TextWriter};

    let document = Document::open(page_of_every_kind()).expect("it opens");
    let page = document.page(0).expect("a page");
    let count = page.annotations().len();
    assert_eq!(count, MARKED + 1);
    let frame = page.text_frame();
    let mut answers = Vec::new();
    for at in 0..count {
        answers.extend_from_slice(format!("annotation {at}").as_bytes());
        answers.push(0);
        match page.annotation_text(at) {
            Ok(text) => {
                let expected = match at {
                    STATES => "On state",
                    MARKED => "Marked",
                    _ => SUBTYPES.get(at).copied().unwrap_or("?"),
                };
                assert_eq!(
                    text.plain_text(),
                    format!("{expected}\n"),
                    "annotation {at}"
                );
                assert!(
                    text.warnings.is_empty(),
                    "annotation {at}: {:?}",
                    text.warnings
                );
                let mut writer = TextWriter::new(TextFormat::Json);
                writer.page(&frame, &text);
                let json = writer.finish();
                answers.extend_from_slice(&(json.len() as u64).to_be_bytes());
                answers.extend_from_slice(json.as_bytes());
            }
            Err(RenderPartError::AnnotationNotDrawn { index, why }) => {
                assert!(at == POPUP || at == HIDDEN, "annotation {at}: {why:?}");
                assert_eq!(index, at);
                answers.extend_from_slice(format!("not drawn: {why:?}").as_bytes());
            }
            Err(other) => panic!("annotation {at}: {other}"),
        }
    }
    let hash = sha(&answers);
    assert_eq!(
        hash, ANNOTATION_TEXT,
        "the annotations' text is not the bytes it was. If two targets \
         disagree, this is a determinism bug; if the extraction changed on \
         purpose, read the JSON first, then paste:\n\n\
         const ANNOTATION_TEXT: &str = \"{hash}\";\n"
    );
}

// ---- edited annotations (AN-06.5) ----------------------------------------------

mod look_support;

/// What `edited_annotations_are_stable_across_targets` hashes: the file its edits write,
/// and the page that file draws. Each is recorded from the first target it runs on, which
/// prints the lines to paste, and held on every other.
const EDITED_ANNOTATIONS: [&str; 2] = [
    "b9b8683e6b153f0ec9419ed0c3082f2df2ff1ab25336bb636116e6a62379b079",
    "c7bdbd9123b69ed8cb875359942ff821bf00c6ba219b699237baeadebd39e14c",
];

/// A page of annotations of every way there is to draw one, added to it: shapes, a line
/// with its caption and a text box in the tests' own face, marks, a stamp, and a note with
/// its window and what answers it.
fn page_of_added_annotations() -> Vec<u8> {
    use look_support::{edited, page_file};
    use tinker_pdf::{annotate, Annotation, AnnotationPayload, Border, BorderEffect};

    let blank = page_file((300.0, 200.0), "/DA (/Cv 12 Tf 0 g)", &[]);
    let document = edited("added annotations", blank, |editor| {
        assert!(editor.append_content(0, b"0.85 0.9 1 rg 0 0 300 70 re f"));

        let mut square = Annotation::square((20.0, 120.0, 90.0, 180.0));
        square.border = Some(Border::solid(2.0));
        if let AnnotationPayload::Shape {
            interior_colour, ..
        } = &mut square.payload
        {
            *interior_colour = Some(vec![1.0, 0.9, 0.6]);
        }
        let mut circle = Annotation::circle((230.0, 130.0, 285.0, 185.0));
        circle.border = Some(Border::styled(5.0, "B"));
        let mut line = Annotation::line((105.0, 125.0), (205.0, 175.0));
        line.contents = Some("AAA".into());
        if let AnnotationPayload::Line {
            endings, caption, ..
        } = &mut line.payload
        {
            *endings = ("OpenArrow".into(), "ClosedArrow".into());
            *caption = true;
        }
        let mut cloud = Annotation::polygon(&[(20.0, 80.0), (70.0, 78.0), (55.0, 110.0)]);
        if let AnnotationPayload::Polygon { border_effect, .. } = &mut cloud.payload {
            *border_effect = Some(BorderEffect {
                style: "C".into(),
                intensity: 1.0,
            });
        }
        let quad = [100.0, 96.0, 180.0, 96.0, 100.0, 80.0, 180.0, 80.0];
        let note = Annotation::text((270.0, 90.0, 290.0, 110.0), "A note");
        for (one, colour) in [
            (square, [0.8, 0.1, 0.1]),
            (circle, [0.1, 0.5, 0.2]),
            (line, [0.1, 0.1, 0.7]),
            (cloud, [0.5, 0.2, 0.6]),
            (Annotation::highlight(&[quad]), [1.0, 0.9, 0.2]),
            (Annotation::squiggly(&[quad]), [0.9, 0.3, 0.1]),
            (
                Annotation::ink(&[vec![(200.0, 80.0), (215.0, 105.0), (230.0, 80.0)]]),
                [0.0, 0.4, 0.4],
            ),
            (
                Annotation::free_text((20.0, 20.0, 100.0, 60.0), "AA AAA", "/Cv 12 Tf 0 0 1 rg"),
                [1.0, 1.0, 0.8],
            ),
            (
                Annotation::stamp((115.0, 20.0, 205.0, 60.0), "Approved"),
                [0.1, 0.6, 0.3],
            ),
            (note, [1.0, 0.8, 0.3]),
        ] {
            let mut one = one;
            one.colour = Some(colour.to_vec());
            let added = annotate::add(editor, 0, &one).expect("it is added");
            if one.contents.as_deref() == Some("A note") {
                let window = Annotation::popup_window(added, (215.0, 20.0, 290.0, 60.0));
                for with in [window, Annotation::reply(added, "An answer")] {
                    annotate::add(editor, 0, &with).expect("it is the note's");
                }
            }
        }
    });
    document.cos().bytes().to_vec()
}

/// **A page of edited annotations is the same bytes on every target** (AN-06):
/// [`page_of_added_annotations`] with its annotations edited every way they can be — turned,
/// moved, dressed again, their points and what they say changed, an entry written by
/// somebody else and the look drawn again for it, a look taken from a display list, and a
/// note removed with its thread — and the file that writes, and the page it draws at two
/// pixels a point, each hashed to a committed value. What is in them is arithmetic on
/// coordinates, `tinker-pdf-math`'s sines, letters the engine draws itself and a face the
/// page embeds, so a default build and a `bundled-fonts` one agree. Before it hashes, it
/// holds the page to have the annotations it should and each of them to draw something of its
/// own, so that a page that stops drawing them fails rather than becoming the pin.
#[test]
fn edited_annotations_are_stable_across_targets() {
    use tinker_pdf::AnnotationKind::{
        Circle, FreeText, Highlight, Ink, Line, Polygon, Square, Squiggly, Stamp, Text,
    };
    use tinker_pdf::{annotate, AnnotationKind, AppearanceKind, Border, Object};

    let input = page_of_added_annotations();
    let document = Document::open(input.clone()).expect("it opens");
    let drawn = Document::open(annotated_page()).expect("it opens");
    let picture = drawn.page(0).expect("a page").display_list();
    let mut editor = document.editor();
    let listed = document.page(0).expect("the page").annotations();
    let of = |kind: &AnnotationKind| {
        let found = listed.iter().find(|one| one.kind == *kind);
        let one = found.unwrap_or_else(|| panic!("the page has a {kind:?}"));
        (one.reference.expect("it is an object"), one.clone())
    };
    let mut change = |kind: AnnotationKind, how: &dyn Fn(&mut tinker_pdf::Annotation)| {
        let (r, mut one) = of(&kind);
        how(&mut one);
        annotate::update(&mut editor, r, &one).unwrap_or_else(|error| panic!("{kind:?}: {error}"));
    };
    change(Square, &|one| {
        assert!(one.turn(30.0));
        one.border = Some(Border::dashed(3.0, &[6.0, 2.0]));
    });
    change(Circle, &|one| {
        one.move_by(-8.0, 6.0);
        one.fill_opacity = Some(0.5);
    });
    change(Line, &|one| {
        assert!(one.turn(-12.5));
        *one.endings_mut().expect("a line's") = ("Diamond".into(), "Butt".into());
    });
    change(Polygon, &|one| {
        one.vertices_mut().expect("its own").push((30.0, 118.0));
        one.opacity = Some(0.6);
    });
    change(Highlight, &|one| {
        let quads = one.quads_mut().expect("its own");
        quads.push([190.0, 92.0, 250.0, 98.0, 192.0, 72.0, 252.0, 78.0]);
        one.blend_mode = Some("Darken".into());
    });
    change(Ink, &|one| {
        let strokes = one.strokes_mut().expect("its own");
        strokes.push(vec![(205.0, 90.0), (225.0, 90.0)]);
        one.border = Some(Border::solid(2.5));
    });
    change(FreeText, &|one| {
        assert!(one.turn(8.0));
        one.contents = Some("A AA\nAAA A".into());
    });

    let (stamp, _) = of(&Stamp);
    let mut dict = match editor.get(stamp) {
        Some(Object::Dict(dict)) => dict,
        other => panic!("{other:?}"),
    };
    let name = Object::Name(editor.intern(b"Draft"));
    dict.insert(editor.intern(b"Name"), name);
    editor.put(stamp, Object::Dict(dict));
    assert_eq!(annotate::refresh(&mut editor, 0), Ok(vec![stamp]));
    let (squiggle, _) = of(&Squiggly);
    annotate::set_appearance(
        &mut editor,
        squiggle,
        AppearanceKind::Normal,
        None,
        &picture,
    )
    .expect("it is shown by the picture");
    let gone = annotate::remove(&mut editor, of(&Text).0).expect("the note is there");
    assert_eq!(gone.len(), 3, "with its window and what answers it");

    let saved = editor.save(&tinker_pdf::WriteOptions::default());
    let document = written_support::rewritten("edited annotations", &input, &saved);
    let page = document.page(0).expect("the page");
    let options = RenderOptions::at_dpi(144.0);
    let kinds: Vec<AnnotationKind> = page.annotations().into_iter().map(|a| a.kind).collect();
    assert_eq!(
        kinds,
        [Square, Circle, Line, Polygon, Highlight, Squiggly, Ink, FreeText, Stamp]
    );
    for (at, kind) in kinds.iter().enumerate() {
        let alone = page.render_annotation(at, &options);
        let alone = alone.unwrap_or_else(|error| panic!("{kind:?}: {error}"));
        assert!(alone.warnings.is_empty(), "{kind:?}: {:?}", alone.warnings);
        let ink = alone.data.iter().filter(|level| **level < 200).count();
        assert!(ink > 100, "{kind:?} draws {ink} dark samples");
    }
    let whole = page.render(&options);
    assert!(whole.warnings.is_empty(), "{:?}", whole.warnings);
    assert_eq!((whole.width, whole.height), (600, 400));
    let found = [sha(&saved), sha(&whole.data)];
    assert_eq!(
        found, EDITED_ANNOTATIONS,
        "the edited annotations are not the file they were, or do not draw the page they \
         did. If two targets disagree, this is a determinism bug; if an appearance or the \
         writer changed on purpose, look at the page first, then paste:\n\n\
         const EDITED_ANNOTATIONS: [&str; 2] = [\n    \"{}\",\n    \"{}\",\n];\n",
        found[0], found[1]
    );
}

/// **A page rendered in bands to PNG is the same bytes on every target**
/// (RC-16.3, `docs/design/banded-output.md`): the `text` page at 300 dpi,
/// drawn in 37-row bands through `Page::render_into` into a
/// `tinker_pdf::PngSink`, is the page's own `to_png` byte for byte, with the
/// page's warnings, and its file's SHA-256 is pinned. So the banded writer's
/// bytes — each band a region of the page drawn through its glyphs, each
/// band's rows handed to one deflater across the bands — are held on every
/// target the roster runs on, `wasm32-wasip1` among them.
#[test]
fn a_page_rendered_in_bands_to_png_is_the_same_bytes_on_every_target() {
    let fixture = GOLDEN
        .iter()
        .find(|fixture| fixture.name == "text")
        .expect("the text page");
    let (document, at) = opened(fixture);
    let page = document.page(at).expect("a page");
    let options = RenderOptions {
        scale: 300.0 / 72.0,
        ..(fixture.options)()
    };
    let whole = page.render(&options);
    // The ink floor and the face, before anything about this page is evidence.
    hashed(fixture, &whole);
    let mut sink = tinker_pdf::PngSink::new(Vec::new());
    let banded = page
        .render_into(&options, 37, &mut sink)
        .expect("a vector takes every band");
    let file = sink.into_inner();
    assert!(
        Some(&file) == whole.to_png().as_ref(),
        "the page drawn in bands is not the page's PNG"
    );
    assert_eq!(banded.warnings, whole.warnings);
    let hash = sha(&file);
    assert_eq!(
        hash, BANDED_PNG,
        "the text page's PNG drawn in bands is not the bytes it was. If two \
         targets disagree, this is a determinism bug; if the render or the \
         writer changed on purpose, look at the page first, then paste:\n\n\
         const BANDED_PNG: &str = \"{hash}\";\n"
    );
}

/// The SHA-256 of the `text` page's PNG at 300 dpi, drawn in 37-row bands
/// ([`a_page_rendered_in_bands_to_png_is_the_same_bytes_on_every_target`]).
const BANDED_PNG: &str = "e1cd53e17365396c7b9c4f7df4def1388f858a5f868293f7fa50c94d3eddb554";

// ---- progressive rendering --------------------------------------------------

/// A page whose forms fan out four deep, each invoking the one below it four
/// times, and the page invoking the top one so: 256 blue one-point squares,
/// each leaf beside sixteen red fills of four hundred segments off the page —
/// a recording past `tinker_pdf_render::MAX_DISPLAY_LIST_BYTES`, so a list
/// of it keeps no calls (`display_list.rs`'s fan-out page).
fn fan_out_page() -> Vec<u8> {
    let heavy = format!(
        "1 0 0 rg 91 1 m {}f\n",
        "92 1 l 92 2 l 91 2 l 91 1 l ".repeat(100)
    );
    let leaf = format!("0 0 1 rg 1 1 1 1 re f\n{}", heavy.repeat(16));
    let fan = |step: u32, name: &str| {
        [(0, 0), (step, 0), (0, step), (step, step)]
            .iter()
            .map(|(x, y)| format!("q 1 0 0 1 {x} {y} cm /{name} Do Q "))
            .collect::<String>()
    };
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 40 40] \
          /Resources << /XObject << /F4 8 0 R >> >> /Contents 4 0 R >>"
            .to_vec(),
        render_support::raw_stream("", fan(16, "F4").as_bytes()),
    ];
    // Object 4 + k is form F(k): F1 the leaf, F(k) stepping by 2^(k-1).
    for k in 1..=4u32 {
        let (content, resources) = if k == 1 {
            (leaf.clone(), "<< >>".to_string())
        } else {
            (
                fan(1 << (k - 1), &format!("F{}", k - 1)),
                format!("<< /XObject << /F{} {} 0 R >> >>", k - 1, k + 3),
            )
        };
        objects.push(render_support::raw_stream(
            &format!("/Type /XObject /Subtype /Form /BBox [0 0 40 40] /Resources {resources}"),
            content.as_bytes(),
        ));
    }
    render_support::raw_pdf(&objects)
}

/// **A render paused every k events is the direct render** (RC-15.4,
/// `docs/design/progressive-render.md`): every fingerprint fixture, with and
/// without its annotations, drawn from its display list in steps of 1, 2, 3,
/// 7 and 64 events with a partial result taken at every pause, finishes as
/// the direct render does — its pixels, size, format and warnings — each
/// step advancing the progress by exactly the budget until the last reaches
/// the list's total, which without annotations is the list's length, and
/// every partial the finished bitmap's size and format. A page started from
/// the page itself is the same render, and so is one under the render
/// controls, its filter paused within its streams. A list that is not
/// retained is one event, the page, drawn by the first step.
#[test]
fn a_render_paused_every_k_events_is_the_direct_render() {
    use tinker_pdf::Progress;

    for fixture in GOLDEN {
        let (document, at) = opened(fixture);
        let page = document.page(at).expect("a page");
        let list = page.display_list();
        for annotations in [true, false] {
            let options = RenderOptions {
                annotations,
                ..(fixture.options)()
            };
            let direct = page.render(&options);
            for budget in [1usize, 2, 3, 7, 64] {
                let what = format!(
                    "{} in steps of {budget}{}",
                    fixture.name,
                    if annotations {
                        ""
                    } else {
                        " without annotations"
                    }
                );
                let mut render = list.render_progressively(&options);
                let total = render.progress().total;
                assert_eq!(render.progress(), Progress { done: 0, total }, "{what}");
                if !annotations && list.is_retained() {
                    assert_eq!(total, list.len(), "{what}: the list's length");
                }
                while !render.is_finished() {
                    let before = render.progress().done;
                    let after = render.step(budget);
                    assert_eq!(
                        after,
                        Progress {
                            done: (before + budget).min(total),
                            total
                        },
                        "{what}"
                    );
                    let partial = render.partial();
                    assert_eq!(
                        (partial.width, partial.height, partial.format),
                        (direct.width, direct.height, direct.format),
                        "{what}: a partial is the bitmap's shape"
                    );
                }
                let finished = render.finish();
                assert_eq!(
                    (finished.width, finished.height, finished.format),
                    (direct.width, direct.height, direct.format),
                    "{what}"
                );
                assert!(finished.data == direct.data, "{what}: the pixels");
                assert_eq!(finished.warnings, direct.warnings, "{what}: the warnings");
            }
        }
        let options = (fixture.options)();
        assert!(
            page.render_progressively(&options).finish().data == page.render(&options).data,
            "{}: started from the page",
            fixture.name
        );
        // Through the render controls' filter, paused within its streams.
        for (cull, black) in [
            (tinker_pdf::Cull::TEXT_ONLY, tinker_pdf::Black::NONE),
            (
                tinker_pdf::Cull::NONE,
                tinker_pdf::Black {
                    text: true,
                    paths: true,
                },
            ),
        ] {
            let options = RenderOptions {
                cull,
                black,
                ..(fixture.options)()
            };
            let mut render = list.render_progressively(&options);
            while !render.is_finished() {
                render.step(3);
            }
            let finished = render.finish();
            let direct = page.render(&options);
            assert!(
                finished.data == direct.data && finished.warnings == direct.warnings,
                "{}: under {cull:?} and {black:?}",
                fixture.name
            );
        }
    }

    let document = Document::open(fan_out_page()).expect("it opens");
    let page = document.page(0).expect("a page");
    let list = page.display_list();
    assert!(!list.is_retained(), "the fan-out page is past the budget");
    let options = RenderOptions::default();
    let mut render = list.render_progressively(&options);
    assert_eq!(render.progress(), Progress { done: 0, total: 1 });
    assert_eq!(render.step(1), Progress { done: 1, total: 1 });
    assert!(render.is_finished());
    let finished = render.finish();
    let direct = page.render(&options);
    assert!(finished.data == direct.data, "the page drawn whole");
    assert_eq!(finished.warnings, direct.warnings);
}

// ---- search patterns (FT-20.4) -----------------------------------------------

/// What `regex_search_is_stable_across_targets` hashes: every hit of its
/// patterns, recorded from the first target it runs on, which prints the line
/// to paste, and held on every other.
const REGEX_SEARCH: &str = "c75754f10aff1ae966339a13360dd9113e926b66a9f0063ae3444daed3516a76";

/// **A pattern search finds the same quads on every target** (FT-20.4,
/// `docs/design/regex-search.md`): a pattern of each construct family —
/// literals and code points, classes and shorthands, anchors and word
/// boundaries, alternation and groups, greedy and lazy counts — searched on
/// each page of the document search's fingerprint under every combination of
/// the three switches, each hit's quad's corners by their bits hashed with
/// its page and its pattern. The searches together are held to find hits
/// under each switch before anything is hashed, so a search that stops
/// finding fails here rather than becoming the new pin.
#[test]
fn regex_search_is_stable_across_targets() {
    use tinker_pdf::{SearchOptions, SearchPattern};

    let doc = searched_document();
    let patterns = [
        "the",
        "R\\xE9sum\\xE9|resume",
        "\\bcat\\w*",
        "\\Bat",
        "a(?: a)+",
        "(?:ab)+",
        "[A-Z]\\w+",
        "[^\\w\\s]+",
        "^\\w+",
        "\\S+$",
        "o.*?e",
        "o.*e",
        "\\w{4,6}?\\b",
        "[a-z]{3}",
        "x?y?z?",
    ];
    let mut answers = Vec::new();
    let mut found = [0usize; 8];
    for bits in 0..8u8 {
        let options = SearchOptions {
            case_sensitive: bits & 1 != 0,
            whole_word: bits & 2 != 0,
            diacritic_insensitive: bits & 4 != 0,
        };
        for pattern in patterns {
            let parsed = SearchPattern::parse(pattern).expect("each pattern parses");
            answers.extend_from_slice(pattern.as_bytes());
            answers.push(bits);
            for page in 0..doc.page_count() {
                let text = doc.page(page).expect("a page").text();
                let quads = text.search_pattern(&parsed, &options);
                found[usize::from(bits)] += quads.len();
                answers.extend_from_slice(&page.to_be_bytes());
                answers.extend_from_slice(&(quads.len() as u64).to_be_bytes());
                for quad in &quads {
                    for (x, y) in [quad.ul, quad.ur, quad.ll, quad.lr] {
                        answers.extend_from_slice(&x.to_bits().to_be_bytes());
                        answers.extend_from_slice(&y.to_bits().to_be_bytes());
                    }
                }
            }
        }
    }
    for (bits, count) in found.iter().enumerate() {
        assert!(*count >= 40, "options {bits:03b} found {count} hits");
    }
    let hash = sha(&answers);
    assert_eq!(
        hash, REGEX_SEARCH,
        "the pattern search's hits are not the ones they were. If two targets \
         disagree, this is a determinism bug; if the search changed on purpose, \
         read its hits first, then paste:\n\n\
         const REGEX_SEARCH: &str = \"{hash}\";\n"
    );
}

// ---- selection and copy (FT-23.3) --------------------------------------------

/// What `selection_is_stable_across_targets` hashes: the hits, selections,
/// copies and carried points of its pages, recorded from the first target it
/// runs on, which prints the line to paste, and held on every other.
const SELECTION: &str = "86103a6f254df17221a4eb79fd962255d4090fca9fcf6abed59c8af68f32ad1c";

/// **Selection and copy give the same answers on every target** (FT-23.3,
/// `docs/design/selection.md`): on each page of the word-box fingerprint's
/// document — a left-to-right page with a line turned thirty degrees, a
/// right-to-left line drawn in visual order, and the first page under
/// `/Rotate 90` and a crop box — the character a grid of points over the
/// crop box hits; the selection between pairs of its characters' centres
/// under each snap, its ends, every quad's line and corners by their bits and
/// its copied text; the text of the crop box's quarters by the rectangle
/// rule; and the crop box's corners carried onto a picture at 72 and 150
/// pixels an inch and back, by their bits, hashed together. Before it hashes,
/// it holds each page's whole selection to copy `plain_text()` less its last
/// line feed, so a copy that stops reading fails here rather than becoming
/// the pin.
#[test]
fn selection_is_stable_across_targets() {
    use tinker_pdf::{Snap, TextPosition};

    let doc = word_box_document();
    let mut answers = Vec::new();
    let push_position = |answers: &mut Vec<u8>, position: Option<TextPosition>| match position {
        Some(p) => {
            answers.push(1);
            for n in [p.block, p.line, p.char] {
                answers.extend_from_slice(&(n as u64).to_be_bytes());
            }
        }
        None => answers.push(0),
    };
    let mut quads = 0usize;
    for index in 0..doc.page_count() {
        let page = doc.page(index).expect("a page");
        let text = page.text();
        let (x0, y0, x1, y1) = page.crop_box();
        for i in 0..=8 {
            for j in 0..=8 {
                let point = (
                    x0 + (x1 - x0) * f64::from(i) / 8.0,
                    y0 + (y1 - y0) * f64::from(j) / 8.0,
                );
                push_position(&mut answers, text.hit(point));
            }
        }
        let centres: Vec<(f64, f64)> = text
            .lines()
            .iter()
            .flat_map(|line| line.chars.iter())
            .map(|c| {
                let (a, b, c, d) = c.quad.bounds();
                ((a + c) / 2.0, (b + d) / 2.0)
            })
            .collect();
        let n = centres.len();
        assert!(n >= 10, "page {index} reads {n} characters");
        for (from, to) in [
            (0, n - 1),
            (n / 4, 3 * n / 4),
            (3 * n / 4, n / 4),
            (n / 2, n / 2),
            (1, n - 2),
        ] {
            for snap in [Snap::Character, Snap::Word, Snap::Line] {
                let selection = text
                    .select(centres[from], centres[to], snap)
                    .expect("a selection between two characters");
                push_position(&mut answers, Some(selection.start));
                push_position(&mut answers, Some(selection.end));
                answers.extend_from_slice(&(selection.quads.len() as u64).to_be_bytes());
                for q in &selection.quads {
                    quads += 1;
                    answers.extend_from_slice(&(q.block as u64).to_be_bytes());
                    answers.extend_from_slice(&(q.line as u64).to_be_bytes());
                    for (x, y) in [q.quad.ul, q.quad.ur, q.quad.ll, q.quad.lr] {
                        answers.extend_from_slice(&x.to_bits().to_be_bytes());
                        answers.extend_from_slice(&y.to_bits().to_be_bytes());
                    }
                }
                answers.extend_from_slice(text.selection_text(&selection).as_bytes());
                answers.push(0);
            }
        }
        let whole = text
            .select(centres[0], centres[n - 1], Snap::Line)
            .expect("the page");
        assert_eq!(
            format!("{}\n", text.selection_text(&whole)),
            text.plain_text(),
            "page {index}: the whole page copies its text"
        );
        let (mx, my) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
        for rect in [
            (x0, y0, mx, my),
            (mx, y0, x1, my),
            (x0, my, mx, y1),
            (mx, my, x1, y1),
        ] {
            answers.extend_from_slice(text.rectangle_text(rect).as_bytes());
            answers.push(0);
        }
        for resolution in [72.0, 150.0] {
            for (x, y) in [(x0, y0), (x1, y0), (x0, y1), (x1, y1)] {
                let (vx, vy) = page.user_to_view(x, y, resolution);
                let (ux, uy) = page.view_to_user(vx, vy, resolution);
                for v in [vx, vy, ux, uy] {
                    answers.extend_from_slice(&v.to_bits().to_be_bytes());
                }
            }
        }
    }
    assert!(quads >= 45, "{quads} quads");
    let hash = sha(&answers);
    assert_eq!(
        hash, SELECTION,
        "the selections and copies are not the ones they were. If two targets \
         disagree, this is a determinism bug; if selection changed on purpose, \
         read its answers first, then paste:\n\n\
         const SELECTION: &str = \"{hash}\";\n"
    );
}

// ---- inferred reading order (FT-30.5) -------------------------------------------

/// What `the_inferred_order_is_stable_across_targets` hashes: the inferred
/// orders and regions of its fixtures, recorded from the first target it runs
/// on, which prints the line to paste, and held on every other.
const INFERRED_ORDER: &str = "69b34e3af43d798959066f50e1eb04af4c0c87504b49861cd981e89a33131b93";

/// The words the inference fixtures' lines are made of.
const INFERENCE_WORDS: &[&str] = &[
    "alpha", "bravo", "charlie", "delta", "echo", "foxtrot", "golf", "hotel", "india", "juliett",
    "kilo", "lima", "mike", "november", "oscar", "papa", "quebec", "romeo", "sierra", "tango",
];

/// A line of words, deterministic in `seed`, at least `length` characters:
/// the same words on every target, since the walk through the words wraps
/// at 64 bits wherever a `usize` is narrower.
fn inference_prose(seed: usize, length: usize) -> String {
    let mut out = String::new();
    let mut at = (seed as u64).wrapping_mul(7);
    let words = INFERENCE_WORDS.len() as u64;
    while out.len() < length {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(INFERENCE_WORDS[(at % words) as usize]);
        at = at.wrapping_mul(31).wrapping_add(17);
    }
    out
}

/// A Helvetica line at `size`, as content.
fn inference_line(x: f64, y: f64, size: f64, text: &str) -> String {
    format!("BT /F1 {size} Tf {x} {y} Td ({text}) Tj ET\n")
}

/// The two-column page the inference reads `rows` lines down each column of,
/// drawn across the page line by line as a producer writing across both
/// columns draws it, each line beginning with `seed`'s words.
fn inference_columns(rows: usize, seed: usize) -> String {
    let mut out = String::new();
    for row in 0..rows {
        for (column, x) in [(0usize, 72.0), (1, 324.0)] {
            let last = row % 5 == 4;
            let y = 720.0 - row as f64 * 12.0 - (row / 5) as f64 * 10.0;
            let text = inference_prose(seed + column * 1000 + row, if last { 18 } else { 36 });
            out.push_str(&inference_line(x, y, 10.0, &text));
        }
    }
    out
}

/// The four documents the inference fingerprint reads, built here so the
/// `wasm32-wasip1` leg needs no file: two columns drawn across the page; a
/// page of body text with two raised reference marks and two notes under a
/// rule, drawn note, body, note; six pages of two columns with a running
/// head, verso and recto, and a page number; and three paragraph lines, a
/// ruled table of two rows by three columns whose first column's cells hold
/// two lines, and three more, beside a column of text.
fn inference_documents() -> Vec<(&'static str, Document)> {
    let page = |label: &str, pages: Vec<String>| -> Document {
        let mut builder = DocumentBuilder::new();
        builder.add_base_font(b"F1", b"Helvetica");
        for content in &pages {
            builder.add_page(612.0, 792.0, |page| page.raw(content.as_bytes()));
        }
        Document::open(built(label, builder)).expect("it opens")
    };

    let columns = page("the inferred two columns", vec![inference_columns(30, 0)]);

    let mut footnoted = String::new();
    let note = |mark: &str, y: f64, first: &str, second: &str| -> String {
        format!(
            "BT 72 {y} Td /F1 5 Tf 3 Ts ({mark}) Tj 0 Ts /F1 8 Tf ( {first}) Tj ET\n{}",
            inference_line(72.0, y - 10.0, 8.0, second)
        )
    };
    footnoted.push_str(&note(
        "2",
        82.0,
        "The second note, after it.",
        "And its second line.",
    ));
    for row in 0..20 {
        let y = 720.0 - row as f64 * 12.0;
        let text = inference_prose(row, 70);
        footnoted.push_str(&match row {
            3 | 12 => format!(
                "BT /F1 10 Tf 72 {y} Td ({text}) Tj /F1 6 Tf 4 Ts ({}) Tj 0 Ts /F1 10 Tf ( more) Tj ET\n",
                if row == 3 { "1" } else { "2" }
            ),
            _ => inference_line(72.0, y, 10.0, &text),
        });
    }
    footnoted.push_str("0.5 w 72 120 m 222 120 l S\n");
    footnoted.push_str(&note(
        "1",
        105.0,
        "The first note, at the foot",
        "of the page it annotates.",
    ));
    let footnoted = page("the inferred footnotes", vec![footnoted]);

    let furnished: Vec<String> = (0..6)
        .map(|at| {
            let (head, x) = if at % 2 == 0 {
                ("A Treatise On Columns", 72.0)
            } else {
                ("Chapter Two: The Gap", 420.0)
            };
            let mut content = inference_line(300.0, 40.0, 9.0, &(at + 1).to_string());
            content.push_str(&inference_columns(20, at * 100));
            content.push_str(&inference_line(x, 760.0, 9.0, head));
            content
        })
        .collect();
    let furnished = page("the inferred furniture", furnished);

    let cells: [(usize, usize, &[&str]); 6] = [
        (0, 0, &["alpha first", "alpha second"]),
        (0, 1, &["bravo"]),
        (0, 2, &["charlie"]),
        (1, 0, &["delta first", "delta second"]),
        (1, 1, &["echo"]),
        (1, 2, &["foxtrot"]),
    ];
    let mut table = String::from("0.5 w\n");
    for y in [600.0, 570.0, 540.0] {
        table.push_str(&format!("72 {y} m 282 {y} l S\n"));
    }
    for column in 0..4 {
        let x = 72.0 + column as f64 * 70.0;
        table.push_str(&format!("{x} 540 m {x} 600 l S\n"));
    }
    for row in 0..3 {
        let y = 630.0 + (2 - row) as f64 * 12.0;
        table.push_str(&inference_line(72.0, y, 10.0, &inference_prose(row, 30)));
    }
    for (row, column, texts) in cells {
        for (line, text) in texts.iter().enumerate() {
            let (x, y) = (
                76.0 + column as f64 * 70.0,
                588.0 - row as f64 * 30.0 - line as f64 * 12.0,
            );
            table.push_str(&inference_line(x, y, 10.0, text));
        }
    }
    for row in 0..3 {
        let y = 510.0 - row as f64 * 12.0;
        table.push_str(&inference_line(
            72.0,
            y,
            10.0,
            &inference_prose(10 + row, 30),
        ));
    }
    for row in 0..20 {
        let y = 654.0 - row as f64 * 12.0;
        table.push_str(&inference_line(
            340.0,
            y,
            10.0,
            &inference_prose(20 + row, 30),
        ));
    }
    let table = page("the inferred table", vec![table]);

    vec![
        ("two columns", columns),
        ("footnoted", footnoted),
        ("furnished", furnished),
        ("table", table),
    ]
}

/// **The inferred order is the same on every target** (FT-30.5,
/// `docs/design/reading-order.md`): every page of the two-column, footnoted,
/// furnished and table fixtures, inferred with the defaults — each order's
/// permutation, its column count, and each block's role, section and column;
/// and each region of the same inference, its role, its rectangle's corners by
/// their bits, its section, its column and what it holds — hashed. Before it
/// hashes, it holds the regions' order to be the page's inferred order, the
/// columns drawn across the page to be read down them, and the fixtures to
/// read two columns, footnotes, a running head and a page number, and a
/// table, so a fixture that stops exercising the inference fails rather than
/// becoming the pin.
#[test]
fn the_inferred_order_is_stable_across_targets() {
    use tinker_pdf::{InferenceOptions, RegionItem, RegionRole, Role};

    let options = InferenceOptions::default();
    let mut answers = Vec::new();
    let mut roles: Vec<Role> = Vec::new();
    let mut region_roles: Vec<RegionRole> = Vec::new();
    let mut most_columns = 0usize;
    for (name, doc) in inference_documents() {
        for index in 0..doc.page_count() {
            let page = doc.page(index).expect("a page");
            let order = page.inferred_order(&options);
            let regions = page.regions(&options);
            assert_eq!(
                regions.order.permutation, order.permutation,
                "{name}, page {index}: the regions read the page's order"
            );
            most_columns = most_columns.max(order.columns);
            if name == "two columns" {
                assert!(order.moved() > 0, "the columns drawn across are read down");
            }
            answers.extend_from_slice(name.as_bytes());
            answers.push(0);
            answers.extend_from_slice(&index.to_be_bytes());
            answers.extend_from_slice(&(order.columns as u64).to_be_bytes());
            answers.extend_from_slice(&(order.permutation.len() as u64).to_be_bytes());
            for at in &order.permutation {
                answers.extend_from_slice(&(*at as u64).to_be_bytes());
            }
            for block in &order.blocks {
                roles.push(block.role);
                answers.extend_from_slice(format!("{:?}", block.role).as_bytes());
                answers.push(0);
                answers.extend_from_slice(&(block.section as u64).to_be_bytes());
                answers
                    .extend_from_slice(&block.column.map_or(u64::MAX, |c| c as u64).to_be_bytes());
                answers.extend_from_slice(&(block.start as u64).to_be_bytes());
            }
            answers.extend_from_slice(&(regions.regions.len() as u64).to_be_bytes());
            for region in &regions.regions {
                region_roles.push(region.role);
                answers.extend_from_slice(format!("{:?}", region.role).as_bytes());
                answers.push(0);
                let (x0, y0, x1, y1) = region.rect;
                for value in [x0, y0, x1, y1] {
                    answers.extend_from_slice(&value.to_bits().to_be_bytes());
                }
                for value in [region.section, region.column] {
                    answers.extend_from_slice(&value.map_or(u64::MAX, |v| v as u64).to_be_bytes());
                }
                for item in &region.content {
                    let (kind, at) = match *item {
                        RegionItem::Block(at) => (b'b', at),
                        RegionItem::Region(at) => (b'r', at),
                    };
                    answers.push(kind);
                    answers.extend_from_slice(&(at as u64).to_be_bytes());
                }
                answers.push(0);
            }
        }
    }
    assert_eq!(most_columns, 2, "two columns read");
    for role in [
        Role::Footnote,
        Role::RunningHead,
        Role::PageNumber,
        Role::Table,
    ] {
        assert!(roles.contains(&role), "{role:?} read");
    }
    for role in [
        RegionRole::Band,
        RegionRole::Column,
        RegionRole::Footnotes,
        RegionRole::RunningHead,
        RegionRole::PageNumber,
        RegionRole::Table,
    ] {
        assert!(region_roles.contains(&role), "{role:?} placed");
    }
    let hash = sha(&answers);
    assert_eq!(
        hash, INFERRED_ORDER,
        "the inferred orders and regions are not the ones they were. If two \
         targets disagree, this is a determinism bug; if the inference changed \
         on purpose, read its orders first, then paste:\n\n\
         const INFERRED_ORDER: &str = \"{hash}\";\n"
    );
}

// ---- tables written out (FT-32.7a) ---------------------------------------------

/// What `table_exports_are_stable_across_targets` hashes: a document's tables
/// in the four formats, recorded from the first target it runs on, which prints
/// the line to paste, and held on every other.
const TABLE_EXPORTS: &str = "cc3c55085998a81423e0e5cbe698cf36ee32be7dc2a8f3c489c1531283e186cf";

/// The rectangles, drawn as `ruled` cells `(x, y, width, height)`, and the
/// lines, `(x, y, size, text)`, of a page of the export fingerprint.
type RuledPage<'a> = (&'a [[u32; 4]], &'a [(u32, u32, u32, &'a str)]);

/// The three pages the export fingerprint writes the tables of, built here so
/// the `wasm32-wasip1` leg needs no file. From the foot of the first to the
/// head of the second, a ruled table under a shaded header that is repeated,
/// with a cell over two rows, one over two columns, one that holds a table of
/// its own, one of two lines, one of nothing, and every character a format
/// escapes. Under it on the second page, a table set in columns with no rule.
/// And on the third a table its tags state, counted from the right, with a
/// summary, a header of each scope and cells that name theirs.
fn exported_tables() -> Document {
    use tinker_pdf::{TableAttributes, TableScope, Tag};
    let first: RuledPage<'_> = (
        &[
            [72, 240, 140, 20],
            [212, 240, 180, 20],
            [392, 240, 120, 20],
            [72, 200, 140, 40],
            [212, 200, 180, 40],
            [392, 200, 120, 40],
            [72, 110, 140, 90],
            [212, 140, 180, 60],
            [392, 140, 120, 60],
            [212, 110, 180, 30],
            [392, 110, 120, 30],
            [72, 80, 320, 30],
            [392, 80, 120, 30],
            [222, 170, 80, 20],
            [302, 170, 80, 20],
            [222, 150, 80, 20],
            [302, 150, 80, 20],
        ],
        &[
            (72, 700, 10, "What the season sold is over the page."),
            (76, 246, 10, "Item"),
            (216, 246, 10, "Notes"),
            (396, 246, 10, "Price"),
            (76, 226, 10, "Pears, \"Conference\""),
            (216, 226, 10, "a < b & c"),
            (216, 214, 10, "d | e; *f* _g_ `h` [i] ~j~"),
            (396, 226, 10, "1.20"),
            (76, 186, 10, "Boxes"),
            (226, 176, 8, "Small"),
            (306, 176, 8, "36"),
            (226, 156, 8, "Large"),
            (306, 156, 8, "44"),
            (396, 186, 10, "3.10"),
            (216, 126, 10, "each"),
            (396, 126, 10, "=1+1"),
            (76, 96, 10, "In all"),
            (396, 96, 10, "4.30"),
        ],
    );
    let second: RuledPage<'_> = (
        &[
            [72, 700, 140, 20],
            [212, 700, 180, 20],
            [392, 700, 120, 20],
            [72, 670, 140, 30],
            [212, 670, 180, 30],
            [392, 670, 120, 30],
            [72, 640, 140, 30],
            [212, 640, 180, 30],
            [392, 640, 120, 30],
        ],
        &[
            (76, 706, 10, "Item"),
            (216, 706, 10, "Notes"),
            (396, 706, 10, "Price"),
            (76, 686, 10, "Figs"),
            (396, 686, 10, "0.60"),
            (76, 656, 10, "Dates"),
            (216, 656, 10, "new"),
            (396, 656, 10, "0.15"),
            (
                72,
                580,
                10,
                "And what each of the markets took of it, by the week.",
            ),
            (72, 500, 10, "North"),
            (232, 500, 10, "12"),
            (392, 500, 10, "0.4"),
            (72, 486, 10, "South"),
            (232, 486, 10, "7"),
            (392, 486, 10, "0.2"),
            (72, 472, 10, "East"),
            (232, 472, 10, "31"),
            (392, 472, 10, "0.9"),
            (72, 458, 10, "West"),
            (232, 458, 10, "5"),
            (392, 458, 10, "0.1"),
        ],
    );
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    assert!(builder.set_info(b"CreationDate", "D:20260102030405Z"));
    for (cells, lines) in [first, second] {
        builder.add_page(612.0, 792.0, |page| {
            // The first three cells are the header's, shaded.
            let mut content = String::from("0.9 g\n");
            for [x, y, width, height] in &cells[..3] {
                content.push_str(&format!("{x} {y} {width} {height} re f\n"));
            }
            content.push_str("0 g 0.5 w\n");
            for [x, y, width, height] in cells {
                content.push_str(&format!("{x} {y} {width} {height} re S\n"));
            }
            page.raw(content.as_bytes());
            for (x, y, size, text) in lines {
                page.text(b"F1", (*size).into(), (*x).into(), (*y).into(), text);
            }
        });
    }
    builder.add_page(612.0, 792.0, |page| {
        let mut about = TableAttributes::default();
        about.summary = Some("What each weighs".to_string());
        let rows = [
            [
                ("Item", Some(TableScope::Both)),
                ("Weight", Some(TableScope::Column)),
            ],
            [("Pear", Some(TableScope::Row)), ("180.5 g", None)],
        ];
        page.tagged_with(&Tag::new(b"Table").table(about), |page| {
            for (row, cells) in (0u32..).zip(rows) {
                page.tagged_with(&Tag::new(b"TR"), |page| {
                    for (x, (text, scope)) in [300.0, 100.0].into_iter().zip(cells) {
                        let mut attributes = TableAttributes::default();
                        attributes.scope = scope;
                        let tag = if scope.is_some() {
                            Tag::new(b"TH").id(text.as_bytes())
                        } else {
                            attributes.headers = vec![b"Weight".to_vec(), b"Pear".to_vec()];
                            Tag::new(b"TD")
                        };
                        let y = 700.0 - 20.0 * f64::from(row);
                        page.tagged_with(&tag.table(attributes), |page| {
                            page.text(b"F1", 10.3, x, y, text);
                        });
                    }
                });
            }
        });
    });
    Document::open(built("the exported tables", builder)).expect("it opens")
}

/// **A document's tables are written out as the same bytes on every target**
/// (FT-32, `docs/design/table-reconstruction.md`, "Exports"): the tables of
/// three pages in CSV, Markdown, JSON and HTML, hashed together. Each box is
/// arithmetic on the page's quads, so a last-place difference between targets
/// is another hash wherever it reaches a third place. Before it hashes, it holds
/// the pages to have what the formats write: a table joined over two pages under
/// a header it repeats, one inside a cell of it, spans, one inferred from
/// alignment and one the tree states, so pages that stop reading fail rather
/// than become the pin.
#[test]
fn table_exports_are_stable_across_targets() {
    use tinker_pdf::{TableFormat, TableOptions, TableWriter};

    let document = exported_tables();
    let mut answers = Vec::new();
    for (name, format, holds) in [
        (
            "csv",
            TableFormat::Csv,
            &[
                "# pages 1-2, table 1\r\nItem,Notes,Price\r\n",
                "\"Pears, \"\"Conference\"\"\"",
                "# page 2, table 2\r\nNorth,12,0.4\r\n",
                "# page 3, table 1\r\nItem,Weight\r\n",
            ][..],
        ),
        (
            "md",
            TableFormat::Markdown,
            &[
                "## Pages 1-2, table 1\n\n| Item | Notes | Price |\n",
                "d \\| e; \\*f\\* \\_g\\_ \\`h\\` \\[i\\] \\~j\\~",
            ],
        ),
        (
            "json",
            TableFormat::Json,
            &[
                "\"evidence\":\"ruled\",\"header_evidence\":\"fill-beneath\",\"rows\":7,",
                "\"evidence\":\"aligned\"",
                "\"source\":\"stated\",\"summary\":\"What each weighs\"",
                "\"tables\":[{\"at\":[0,",
                "\"repeated\":1}]",
                "\"rtl\":true",
            ],
        ),
        (
            "html",
            TableFormat::Html,
            &[
                "<td rowspan=\"2\">Boxes</td>",
                "<td colspan=\"2\">In all</td>",
                "a &lt; b &amp; c<br>d | e",
                "<th scope=\"row\">Pear</th>",
                " dir=\"rtl\"",
            ],
        ),
    ] {
        let mut writer = TableWriter::new(format);
        for page in document.tables(0..document.page_count(), &TableOptions::default()) {
            writer.page(&page);
        }
        let written = writer.finish();
        for part in holds {
            assert!(written.contains(part), "{name} has no {part:?}:\n{written}");
        }
        answers.extend_from_slice(name.as_bytes());
        answers.push(0);
        answers.extend_from_slice(&(written.len() as u64).to_be_bytes());
        answers.extend_from_slice(written.as_bytes());
    }
    let hash = sha(&answers);
    assert_eq!(
        hash, TABLE_EXPORTS,
        "the exported tables are not the ones they were. If two targets \
         disagree, this is a determinism bug; if an export or the inference \
         changed on purpose, read what it writes first, then paste:\n\n\
         const TABLE_EXPORTS: &str = \"{hash}\";\n"
    );
}

// ---- a document as Markdown and in chunks (FT-25.10) -----------------------------

/// What `markdown_export_is_stable_across_targets` hashes: a book's Markdown and its
/// chunks, by its tags and by what its pages draw, recorded from the first target it runs
/// on, which prints the line to paste, and held on every other.
const MARKDOWN_EXPORT: &str = "f29844e045e75af739e093dc4f96ee8ec7fb7732dba8f017517b6dec72ecddc6";

/// The book the export's fingerprint is of, built here so the `wasm32-wasip1` leg needs no
/// file: a chapter over several pages, with headings, a paragraph that a page's end cuts,
/// lists in lists with numbers of their own, a table whose cells span, emphasis in a word,
/// a link of each kind, an image, a formula, accented letters, and text that Markdown
/// would read as its own. The formula is set in a face of the book's own, so that every
/// build draws it alike, its variables in letters that are not the ones they are. The
/// links are not underlined: an underline that starts beside a cell's side is a rule of
/// the table to the inference.
fn exported_book() -> Document {
    use mathml_support::face::MathFace;
    use tinker_pdf::OpenOptions;

    let container = concat!(
        r#"<?xml version="1.0" encoding="UTF-8"?>"#,
        r#"<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">"#,
        r#"<rootfiles><rootfile full-path="EPUB/content.opf" "#,
        r#"media-type="application/oebps-package+xml"/></rootfiles></container>"#
    );
    let package = concat!(
        r#"<?xml version="1.0" encoding="utf-8"?>"#,
        r#"<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="pub-id">"#,
        r#"<metadata xmlns:dc="http://purl.org/dc/elements/1.1/">"#,
        r#"<dc:identifier id="pub-id">urn:uuid:1f0c2c1e-0000-4000-8000-0000000000d2</dc:identifier>"#,
        r#"<dc:title>An Exported Book</dc:title><dc:language>en</dc:language>"#,
        r#"</metadata><manifest>"#,
        r#"<item id="c1" href="chapter.xhtml" media-type="application/xhtml+xml" properties="mathml"/>"#,
        r#"<item id="i1" href="dot.png" media-type="image/png"/>"#,
        r#"<item id="f1" href="face.ttf" media-type="font/ttf"/>"#,
        r#"</manifest><spine><itemref idref="c1"/></spine></package>"#
    );
    let long = "It goes on for some lines, and Mr. Grey saw no end of it. ".repeat(12);
    let chapter = format!(
        concat!(
            r#"<?xml version="1.0" encoding="utf-8"?>"#,
            r#"<html xmlns="http://www.w3.org/1999/xhtml" xml:lang="en"><head>"#,
            r#"<title>A Chapter</title><style>td, th {{ border: 1px solid }} a {{ text-decoration: none }}"#,
            r#"@font-face {{ font-family: Face; src: url(face.ttf) }} math {{ font-family: Face }}"#,
            r#"</style></head><body>"#,
            "<h1>Of caf\u{e9}s &amp; *stars*</h1>",
            r#"<p id="top">Un<i>believ</i>able, <b>bold</b>, and <b><i>both</i></b>: 1. of "#,
            r##"<a href="https://example.com/a_b?c=(d)">a link</a>, 2. of <a href="#end">the end</a>.</p>"##,
            "<p>{long}</p><h2>Lists</h2>",
            "<ul><li>one<ol start=\"3\"><li>three</li><li value=\"7\">seven</li></ol></li>",
            "<li><p>two</p><p>and more of it</p></li></ul>",
            r#"<p><img src="dot.png" alt="A [dot]"/></p>"#,
            r#"<p>Here <math xmlns="http://www.w3.org/1998/Math/MathML"><mi>x</mi><mo>*</mo>"#,
            r#"<msup><mi>y</mi><mn>2</mn></msup></math> is a formula.</p>"#,
            r#"<h2 id="end">The end</h2>"#,
            r#"<table><tr><th rowspan="2">Kind</th><th colspan="2">How many</th></tr>"#,
            "<tr><th>now</th><th>then</th></tr>",
            r##"<tr><td>dots &lt; 5</td><td>1</td><td><p>two</p><p><a href="#top">or so</a></p></td></tr>"##,
            "</table><p># 1. - &gt; `The` _last_ [words].</p></body></html>"
        ),
        long = long
    );
    let book = zip_archive(&[
        ("mimetype", b"application/epub+zip".to_vec()),
        ("META-INF/container.xml", container.as_bytes().to_vec()),
        ("EPUB/content.opf", package.as_bytes().to_vec()),
        ("EPUB/chapter.xhtml", chapter.into_bytes()),
        ("EPUB/dot.png", rgba_png(24, 24)),
        ("EPUB/face.ttf", MathFace::committed().sfnt),
    ]);
    let options = OpenOptions::at_page(300.0, 260.0);
    converted(
        "an exported book",
        Document::open_with(book, &options).expect("it opens"),
    )
}

/// **A document's Markdown and its chunks are the same bytes on every target** (FT-25,
/// `docs/design/markdown-export.md`): [`exported_book`] exported by its tags and with
/// them hidden, each export's Markdown and the JSON of its chunks, of two budgets, hashed
/// together. A chunk's boxes are arithmetic on the page's quads, and what the pages draw
/// is told apart by where and how large it is, so a last-place difference between targets
/// is another hash wherever it reaches one of those. Before it hashes, it holds the export
/// to have each thing the book does, so a book that stops saying one fails rather than
/// becomes the pin.
#[cfg(feature = "epub")]
#[test]
fn markdown_export_is_stable_across_targets() {
    use tinker_pdf::export::{ChunkOptions, ExportOptions};
    use tinker_pdf::InferenceOptions;

    let document = exported_book();
    let hidden = ExportOptions {
        inference: InferenceOptions {
            hide_structure: true,
        },
        ..ExportOptions::default()
    };
    let both = [
        "# Of caf\u{e9}s & \\*stars\\*\n",
        "Un*believ*able, **bold**, and ***both***: 1. of [a link](<https://example.com/a_b?c=(d)>)",
        ", 2. of [the end](#page-4).\n",
        " no end of it.\n\n<div id=\"page-2\"></div>\n\n<div id=\"page-3\"></div>\n",
        "- one\n\n  3. three\n  7. seven\n\n- two\n\n  and more of it\n",
        "<mi>x</mi><mo>&#42;</mo><msup><mi>y</mi><mn>2</mn></msup></math> is a formula.\n",
        "<td>dots &lt; 5</td><td>1</td><td><p>two</p><p><a href=\"#page-1\">or so</a></p></td>",
        "\\# 1. - > \\`The\\` \\_last\\_ \\[words\\].\n",
    ];
    let stated = [
        "![A \\[dot\\]](p0003-000)\n",
        "<th rowspan=\"2\">Kind</th><th colspan=\"2\">How many</th>",
    ];
    let drawn = [
        "![](p0003-000)\n",
        "<td rowspan=\"2\"><strong>Kind</strong></td><td colspan=\"2\"><strong>How many</strong></td>",
    ];
    let mut answers = Vec::new();
    for (options, own) in [(ExportOptions::default(), stated), (hidden, drawn)] {
        let export = document.export(&options);
        let written = export.markdown();
        for part in both.iter().chain(&own) {
            assert!(written.contains(part), "there is no {part:?} in\n{written}");
        }
        let texts = [80, 400].map(|budget| export.chunks(&ChunkOptions { budget }).to_json());
        assert!(
            texts.iter().all(|json| json.contains("\"quad\":[")),
            "{texts:?}"
        );
        for text in [written].iter().chain(&texts) {
            answers.extend_from_slice(&(text.len() as u64).to_be_bytes());
            answers.extend_from_slice(text.as_bytes());
        }
    }
    let hash = sha(&answers);
    assert_eq!(
        hash, MARKDOWN_EXPORT,
        "the exported book is not the one it was. If two targets disagree, this is a \
         determinism bug; if the export or the inference changed on purpose, read what it \
         writes first, then paste:\n\n\
         const MARKDOWN_EXPORT: &str = \"{hash}\";\n"
    );
}

// ---- a document's fonts corrected by their outlines (FT-35.5) ------------------

/// What `a_corrected_to_unicode_is_stable_across_targets` hashes: a document
/// saved in each write mode with what its glyphs' outlines were read as in its
/// fonts, recorded from the first target it runs on, which prints the line to
/// paste, and held on every other.
const CORRECTED_TO_UNICODE: &str =
    "2ed7c24ade69051ec8f5e90b8e545d19651f4c5aabec1fc1ac0c8621b47c4e42";

/// Fonts that say nothing of their codes, one for each way a code reaches its
/// glyph, corrected by the outlines of the committed face
/// (`docs/design/glyph-matching.md`, "Writing the correction"). The face is
/// handed in, before those a build carries, so that every build looks the
/// glyphs up among the same. Each file is held to read as the page was written
/// before it is hashed, so a match that stops being made fails here rather
/// than becoming the pin.
#[test]
fn a_corrected_to_unicode_is_stable_across_targets() {
    let unsaid = outline_support::unsaid();
    let face = tinker_pdf::FontMetrics::from_bytes(outline_support::SANS.to_vec());
    let document = Document::open(unsaid.bytes.clone()).expect("it opens");
    let document = document.with_known_faces(vec![face.expect("it is measured")]);
    let matches = document.outline_matches();
    let mut answers = Vec::new();
    for mode in [
        tinker_pdf::WriteMode::Incremental,
        tinker_pdf::WriteMode::Rewrite,
    ] {
        let mut editor = document.editor();
        let fonts = tinker_pdf::write_matched_to_unicode(&mut editor, &matches);
        assert_eq!(fonts.len(), unsaid.lines.len(), "{fonts:?}");
        let saved = editor.save(&tinker_pdf::WriteOptions {
            mode,
            ..tinker_pdf::WriteOptions::default()
        });
        let label = format!("a page corrected by its outlines, {mode:?}");
        let read = written_support::rewritten(&label, unsaid.bytes.as_slice(), saved.as_slice());
        let page = read.page(0).expect("a page").text();
        assert_eq!(page.plain_text(), unsaid.text(), "{mode:?}");
        assert!(page.warnings.is_empty(), "{mode:?}: {:?}", page.warnings);
        answers.extend_from_slice(&(saved.len() as u64).to_be_bytes());
        answers.extend_from_slice(&saved);
    }
    let hash = sha(&answers);
    assert_eq!(
        hash, CORRECTED_TO_UNICODE,
        "the corrected files are not the ones they were. If two targets \
         disagree, this is a determinism bug; if the matching, the CMap or the \
         writer changed on purpose, read a saved file's text first, then \
         paste:\n\nconst CORRECTED_TO_UNICODE: &str =\n    \"{hash}\";\n"
    );
}

// ---- vector data and its drawings (FT-26.3) ------------------------------------

/// What `vector_data_is_stable_across_targets` hashes: the items, scopes and
/// drawings of its page, recorded from the first target it runs on, which
/// prints the line to paste, and held on every other.
const VECTOR_DATA: &str = "a6eb250a0281377e795a62aef79d6e2af237fdfa8fe15d9ca725cd0ef8570707";

/// The page the vector-data fingerprint reads, built here so the
/// `wasm32-wasip1` leg needs no file: a background and a page-wide frame; a
/// dashed, capped and joined stroke and a curve's fill under a turned CTM; a
/// stroke under a CTM that scales its axes apart; a `B` path and a
/// transparency group at `ca 0.5` inside a clip; an even-odd CMYK fill; a
/// dashed line drawn as pieces; and a square annotation whose appearance
/// fills — on a page whose crop box is not its media box.
fn vector_fingerprint_page() -> Vec<u8> {
    let content = b"0.95 g 0 0 300 200 re f\n\
        0 g 1 w 4 4 292 192 re S\n\
        q 0.866025 0.5 -0.5 0.866025 60 40 cm\n\
        1 0 0 RG 2 w [3 1.5] 0.25 d 1 J 1 j 0 0 m 30 0 l 30 20 l h S\n\
        0 0 1 rg 5 5 m 10 15 20 25 25 5 c h f\n\
        Q\n\
        q 2 0 0 0.5 150 50 cm 0.5 w 0 0 m 40 0 l 40 40 l S Q\n\
        q 150 100 100 80 re W n\n\
        0.2 0.4 0.6 rg 160 110 30 30 re B\n\
        q /Half gs /Gr0 Do Q\n\
        Q\n\
        0.25 0.5 0.75 0.1 k 10 150 40 30 re f*\n\
        1 w 70 160 m 74 160 l S 78 160 m 82 160 l S\n";
    classic(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] /CropBox [2 2 298 198] \
          /Contents 4 0 R /Annots [6 0 R] \
          /Resources << /ExtGState << /Half << /ca 0.5 >> >> /XObject << /Gr0 5 0 R >> >> >>"
            .to_vec(),
        stream_object("", content),
        stream_object(
            "/Type /XObject /Subtype /Form /BBox [0 0 300 200] /Group << /S /Transparency >>",
            b"0 1 0 rg 200 130 20 20 re f",
        ),
        b"<< /Type /Annot /Subtype /Square /Rect [260 20 280 40] /AP << /N 7 0 R >> >>".to_vec(),
        stream_object(
            "/Type /XObject /Subtype /Form /BBox [0 0 20 20]",
            b"0 0 1 rg 0 0 20 20 re f",
        ),
    ])
}

/// A page's vector data as bytes: every item's fields, every number by its
/// bits, every scope and warning, and every drawing's items and box.
fn vector_bytes(page: &tinker_pdf::VectorPage) -> Vec<u8> {
    let mut out = Vec::new();
    let number =
        |out: &mut Vec<u8>, value: f64| out.extend_from_slice(&value.to_bits().to_be_bytes());
    let count =
        |out: &mut Vec<u8>, value: usize| out.extend_from_slice(&(value as u64).to_be_bytes());
    let text = |out: &mut Vec<u8>, value: &[u8]| {
        count(out, value.len());
        out.extend_from_slice(value);
    };
    let rect = |out: &mut Vec<u8>, value: Option<(f64, f64, f64, f64)>| match value {
        Some((x0, y0, x1, y1)) => {
            out.push(1);
            for v in [x0, y0, x1, y1] {
                number(out, v);
            }
        }
        None => out.push(0),
    };
    count(&mut out, page.items.len());
    for item in &page.items {
        text(&mut out, format!("{:?}", item.kind).as_bytes());
        count(&mut out, item.segments.len());
        for segment in &item.segments {
            let (tag, points): (u8, Vec<f64>) = match *segment {
                tinker_pdf::PathSegment::MoveTo { x, y } => (0, vec![x, y]),
                tinker_pdf::PathSegment::LineTo { x, y } => (1, vec![x, y]),
                tinker_pdf::PathSegment::CurveTo {
                    x1,
                    y1,
                    x2,
                    y2,
                    x3,
                    y3,
                } => (2, vec![x1, y1, x2, y2, x3, y3]),
                tinker_pdf::PathSegment::Close => (3, Vec::new()),
            };
            out.push(tag);
            for v in points {
                number(&mut out, v);
            }
        }
        out.push(u8::from(item.even_odd));
        for paint in [&item.fill, &item.stroke] {
            match paint {
                Some(paint) => {
                    out.push(1);
                    out.extend_from_slice(&paint.light);
                    for v in paint.wide {
                        out.extend_from_slice(&v.to_be_bytes());
                    }
                    match paint.ink {
                        Some(ink) => {
                            out.push(1);
                            out.extend_from_slice(&ink);
                        }
                        None => out.push(0),
                    }
                    text(&mut out, format!("{:?}", paint.family).as_bytes());
                    text(&mut out, paint.space.as_deref().unwrap_or(b"-"));
                    text(&mut out, paint.pattern.as_deref().unwrap_or(b"-"));
                    number(&mut out, paint.alpha);
                }
                None => out.push(0),
            }
        }
        match &item.line {
            Some(line) => {
                out.push(1);
                number(&mut out, line.width);
                text(
                    &mut out,
                    format!("{:?} {:?}", line.cap, line.join).as_bytes(),
                );
                number(&mut out, line.miter_limit);
                count(&mut out, line.dashes.len());
                for v in &line.dashes {
                    number(&mut out, *v);
                }
                number(&mut out, line.dash_phase);
            }
            None => out.push(0),
        }
        for v in item.ctm {
            number(&mut out, v);
        }
        text(&mut out, format!("{:?}", item.blend).as_bytes());
        out.push(u8::from(item.soft_masked));
        match item.soft_mask {
            Some(at) => {
                out.push(1);
                count(&mut out, at);
            }
            None => out.push(0),
        }
        for list in [&item.clips, &item.scopes] {
            count(&mut out, list.len());
            for at in list {
                count(&mut out, *at);
            }
        }
        out.push(u8::from(item.glyph));
        rect(&mut out, item.bbox);
        rect(&mut out, item.visible);
        number(&mut out, item.page_width().unwrap_or(-1.0));
    }
    count(&mut out, page.scopes.len());
    for scope in &page.scopes {
        text(&mut out, format!("{scope:?}").as_bytes());
    }
    count(&mut out, page.warnings.len());
    for warning in &page.warnings {
        text(&mut out, format!("{warning:?}").as_bytes());
    }
    count(&mut out, page.drawings.len());
    for drawing in &page.drawings {
        count(&mut out, drawing.items.len());
        for at in &drawing.items {
            count(&mut out, *at);
        }
        rect(&mut out, Some(drawing.bbox));
    }
    out
}

/// **A page's vector data and its drawings are the same on every target**
/// (FT-26.3, `docs/design/vector-data.md`): the items of a built page — turned,
/// unevenly scaled, dashed, clipped, grouped and in an annotation's
/// appearance — with their scopes and the drawings they cluster into, every
/// number by its bits, hashed to a committed value. An item copies recorded
/// numbers and carries them through the CTM, a stroke's page width is one
/// product and one `sqrt`, and the drawings compare boxes padded by one sum,
/// so a last-place difference between targets is another hash. Before it
/// hashes, it holds the page to its known drawings — the background and the
/// frame a drawing each, the dashed pieces one — and to a `B` item and a
/// group's scope, so a page that stops reading fails rather than becomes the
/// pin.
#[test]
fn vector_data_is_stable_across_targets() {
    let document = Document::open(vector_fingerprint_page()).expect("it opens");
    let page = document.page(0).expect("a page");
    let read = page.vector_data(&tinker_pdf::VectorOptions {
        annotations: true,
        ..tinker_pdf::VectorOptions::default()
    });
    assert!(read.warnings.is_empty(), "{:?}", read.warnings);
    assert!(
        read.items
            .iter()
            .any(|item| item.kind == tinker_pdf::ItemKind::FillStroke),
        "the B path is one item"
    );
    assert!(read
        .scopes
        .iter()
        .any(|scope| matches!(scope, tinker_pdf::VectorScope::Group { .. })));
    let drawings: Vec<Vec<usize>> = read.drawings.iter().map(|d| d.items.clone()).collect();
    assert_eq!(drawings[0], [0], "the background is a page frame");
    assert_eq!(drawings[1], [1], "the frame is a page frame");
    let pieces: Vec<usize> = read
        .items
        .iter()
        .enumerate()
        .filter(|(_, item)| {
            matches!(item.segments.first(),
                Some(tinker_pdf::PathSegment::MoveTo { y, .. }) if *y == 160.0)
        })
        .map(|(at, _)| at)
        .collect();
    assert_eq!(pieces.len(), 2);
    assert!(
        drawings.contains(&pieces),
        "the dashed line's pieces are one drawing: {drawings:?}"
    );

    let hash = sha(&vector_bytes(&read));
    assert_eq!(
        hash, VECTOR_DATA,
        "the page's vector data is not what it was. If two targets disagree, \
         this is a determinism bug; if the items or the clustering changed on \
         purpose, read them first, then paste:\n\n\
         const VECTOR_DATA: &str = \"{hash}\";\n"
    );
}

// ---- a template's values (FT-33) ----------------------------------------------

/// What `template_values_are_stable_across_targets` hashes: one template's
/// values read from one page, recorded from the first target it runs on,
/// which prints the line to paste, and held on every other.
const TEMPLATE_VALUES: &str = "9130090fc7e9765a46d5d1de134dc36ec89f3bbaa937f07d12145cb706558c1e";

/// The page the template fingerprint reads, built here so the `wasm32-wasip1`
/// leg needs no file: an invoice's number and date beside their labels, an
/// address under its label, a table of three lines whose second amount is
/// drawn across a column guide, and a total whose currency and amount are two
/// text objects on one baseline, each item a text object in Helvetica.
fn template_page() -> Vec<u8> {
    let items: [(&str, f64, f64); 21] = [
        ("Invoice:", 40.0, 270.0),
        ("INV-0420", 100.0, 270.0),
        ("Date:", 230.0, 270.0),
        ("2026-12-17", 290.0, 270.0),
        ("Ship to:", 40.0, 240.0),
        ("7 Analytical Row", 40.0, 226.0),
        ("Cambridge CB2 1QZ", 40.0, 214.0),
        ("Date", 40.0, 180.0),
        ("Description", 110.0, 180.0),
        ("Amount", 300.0, 180.0),
        ("2026-12-01", 40.0, 166.0),
        ("Coffee beans", 110.0, 166.0),
        ("12.50", 300.0, 166.0),
        ("2026-12-02", 40.0, 152.0),
        ("Annual rent", 110.0, 152.0),
        ("1,250.00", 285.0, 152.0),
        ("2026-12-09", 40.0, 138.0),
        ("Train ticket", 110.0, 138.0),
        ("Total", 240.0, 100.0),
        ("EUR", 290.0, 100.0),
        ("1,262.50", 330.0, 100.0),
    ];
    let mut content = String::new();
    for (text, x, y) in items {
        content.push_str(&format!("BT /F0 10 Tf {x} {y} Td ({text}) Tj ET\n"));
    }
    content.push_str("BT /F0 10 Tf 300 138 Td (34.10) Tj ET\n");
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F0", b"Helvetica");
    builder.add_page(400.0, 300.0, |page| page.raw(content.as_bytes()));
    built("the template fingerprint's page", builder)
}

/// **A template's values are the same on every target** (FT-33,
/// `docs/features/content-and-text.md`, "Templates"): one template — fields
/// placed against their labels, one whose label the page does not hold, a
/// region split at two column guides, one of which passes through an amount,
/// and a region in place — applied to one page, its values written out field
/// by field: each name, its region's four coordinates by their bits, its text
/// and its rows, and then each warning. A region placed against a label is
/// arithmetic on the label's box and a value's words on their boxes, so a
/// last-place difference between targets is another hash. Before it hashes,
/// it holds the values to be read, the guide's word reported and the missing
/// label missed, so a page that stops reading fails rather than becomes the
/// pin.
#[test]
fn template_values_are_stable_across_targets() {
    use tinker_pdf::{Template, TemplateWarning, TextRect};

    let document = Document::open(template_page()).expect("it opens");
    let beside = TextRect::new(55.0, -1.0, 128.0, 11.0);
    let read = Template::new()
        .anchored("number", "Invoice:", beside)
        .anchored("date", "Date:", beside)
        .anchored(
            "ship to",
            "Ship to:",
            TextRect::new(-5.0, -32.0, 200.0, -4.0),
        )
        .anchored("order", "PO:", beside)
        .columns(
            "lines",
            TextRect::new(30.0, 130.0, 390.0, 190.0),
            &[100.0, 290.0],
        )
        .region("total", TextRect::new(285.0, 95.0, 390.0, 112.0))
        .apply(&document.page(0).expect("the page"));
    assert_eq!(read.get("number"), Some("INV-0420"));
    assert_eq!(read.get("date"), Some("2026-12-17"));
    assert_eq!(
        read.get("ship to"),
        Some("7 Analytical Row\nCambridge CB2 1QZ")
    );
    assert_eq!(read.get("order"), None);
    assert_eq!(read.get("total"), Some("EUR 1,262.50"));
    let lines = read
        .values
        .iter()
        .find(|value| value.name == "lines")
        .expect("the table");
    assert_eq!(lines.rows.len(), 4, "{:?}", lines.rows);
    assert_eq!(lines.rows[2], ["2026-12-02", "Annual rent", "1,250.00"]);
    assert_eq!(
        read.warnings,
        [
            TemplateWarning::LabelNotFound {
                field: "order".to_string(),
                label: "PO:".to_string(),
            },
            TemplateWarning::Straddles {
                field: "lines".to_string(),
                row: 2,
                guide: 290.0,
                value: "1,250.00".to_string(),
            },
        ]
    );

    let mut record = Vec::new();
    let text = |record: &mut Vec<u8>, text: &str| {
        record.extend_from_slice(&(text.len() as u64).to_be_bytes());
        record.extend_from_slice(text.as_bytes());
    };
    for value in &read.values {
        text(&mut record, &value.name);
        let (x0, y0, x1, y1) = value.region.bounds();
        for number in [x0, y0, x1, y1] {
            record.extend_from_slice(&number.to_bits().to_be_bytes());
        }
        text(&mut record, &value.text);
        record.extend_from_slice(&(value.rows.len() as u64).to_be_bytes());
        for row in &value.rows {
            record.extend_from_slice(&(row.len() as u64).to_be_bytes());
            for cell in row {
                text(&mut record, cell);
            }
        }
    }
    for warning in &read.warnings {
        match warning {
            TemplateWarning::Straddles {
                field,
                row,
                guide,
                value,
            } => {
                record.push(1);
                text(&mut record, field);
                record.extend_from_slice(&(*row as u64).to_be_bytes());
                record.extend_from_slice(&guide.to_bits().to_be_bytes());
                text(&mut record, value);
            }
            TemplateWarning::LabelNotFound { field, label } => {
                record.push(2);
                text(&mut record, field);
                text(&mut record, label);
            }
        }
    }
    let hash = sha(&record);
    assert_eq!(
        hash, TEMPLATE_VALUES,
        "the template's values are not what they were. If two targets \
         disagree, this is a determinism bug; if the reading changed on \
         purpose, read the values first, then paste:\n\n\
         const TEMPLATE_VALUES: &str = \"{hash}\";\n"
    );
}

// ---- a page's mathematics (FT-34.7) --------------------------------------------

/// What `page_mathematics_is_stable_across_targets` hashes: the formulas read
/// off its page, recorded from the first target it runs on, which prints the
/// line to paste, and held on every other.
const PAGE_MATHEMATICS: &str = "dca0a7b192f741230d7ffc5d2f1445dd6115b44443a24d8d6767b9e8feb11bd8";

/// The formulas of the mathematics fingerprint's page, one of each kind a
/// formula is read back from: a fraction over a radical, a sum between its
/// limits, an integral of a power of a power, a matrix between parentheses
/// drawn of parts, cases after a brace, a binomial and a continued fraction, a
/// brace over a row, a root with an index and a hat, a tensor's indices, and one
/// in a sentence.
const PAGE_FORMULAS: [&str; 10] = [
    "<math display=\"block\"><mi>x</mi><mo>=</mo><mfrac><mrow><mo>−</mo><mi>b</mi><mo>±</mo>\
     <msqrt><msup><mi>b</mi><mn>2</mn></msup><mo>−</mo><mn>4</mn><mi>a</mi><mi>c</mi></msqrt>\
     </mrow><mrow><mn>2</mn><mi>a</mi></mrow></mfrac></math>",
    "<math display=\"block\"><munderover><mo>∑</mo><mrow><mi>i</mi><mo>=</mo><mn>1</mn></mrow>\
     <mi>n</mi></munderover><mi>i</mi><mo>=</mo><mfrac><mrow><mi>n</mi><mo>(</mo><mi>n</mi>\
     <mo>+</mo><mn>1</mn><mo>)</mo></mrow><mn>2</mn></mfrac></math>",
    "<math display=\"block\"><msubsup><mo>∫</mo><mn>0</mn><mi>∞</mi></msubsup>\
     <msup><mi>e</mi><mrow><mo>−</mo><msup><mi>x</mi><mn>2</mn></msup></mrow></msup><mi>d</mi>\
     <mi>x</mi><mo>≤</mo><mn>1</mn></math>",
    "<math display=\"block\"><mo>(</mo><mtable><mtr><mtd><mn>1</mn></mtd><mtd><mi>a</mi></mtd>\
     <mtd><mn>0</mn></mtd></mtr><mtr><mtd><mn>0</mn></mtd><mtd><mfrac><mi>b</mi><mn>2</mn></mfrac>\
     </mtd><mtd><mi>a</mi></mtd></mtr><mtr><mtd><mn>0</mn></mtd><mtd><mn>0</mn></mtd><mtd>\
     <msup><mi>c</mi><mn>2</mn></msup></mtd></mtr></mtable><mo>)</mo><mo>≠</mo><mn>0</mn></math>",
    "<math display=\"block\"><mi>f</mi><mo>=</mo><mo>{</mo><mtable><mtr><mtd><mi>x</mi></mtd>\
     <mtd><mi>x</mi><mo>≥</mo><mn>0</mn></mtd></mtr><mtr><mtd><mo>−</mo><mi>x</mi></mtd>\
     <mtd><mi>x</mi><mo>&lt;</mo><mn>0</mn></mtd></mtr></mtable></math>",
    "<math display=\"block\"><mo>(</mo><mfrac linethickness=\"0\"><mi>n</mi><mi>k</mi></mfrac>\
     <mo>)</mo><mo>≥</mo><mfrac><mn>1</mn><mrow><mn>1</mn><mo>+</mo><mfrac><mn>1</mn><mi>x</mi>\
     </mfrac></mrow></mfrac></math>",
    "<math display=\"block\"><mover><mover accent=\"true\"><mrow><mi>a</mi><mo>+</mo><mi>b</mi>\
     </mrow><mo>⏞</mo></mover><mi>n</mi></mover><mo>≥</mo><mn>0</mn></math>",
    "<math display=\"block\"><mroot><mi>x</mi><mn>3</mn></mroot><mo>≤</mo>\
     <mover accent=\"true\"><mi>y</mi><mo>^</mo></mover></math>",
    "<math display=\"block\"><mmultiscripts><mi>T</mi><none/><mi>a</mi><mi>b</mi><none/>\
     <mprescripts/><mi>c</mi><none/></mmultiscripts><mo>∈</mo><mi>ℝ</mi></math>",
    "<math><msubsup><mi>x</mi><mi>i</mi><mn>2</mn></msubsup><mo>≤</mo><mn>1</mn></math>",
];

/// The page: a line of words before each of [`PAGE_FORMULAS`], the last of
/// them in a sentence, laid out from their MathML. Its words and its formulas
/// are set in the committed mathematics face, which the page's own style
/// carries, so every build lays out one page.
#[cfg(feature = "html")]
fn page_of_formulas() -> Vec<u8> {
    use mathml_support::face::{data_url, MathFace};
    use tinker_pdf::{FromHtml as _, PageBox};

    let (inline, displayed) = PAGE_FORMULAS.split_last().expect("formulas");
    let displayed: String = displayed
        .iter()
        .map(|formula| {
            format!("<p>A line of words, longer than the formula under it.</p>{formula}")
        })
        .collect();
    let markup = format!(
        "<!DOCTYPE html><html lang=\"en\"><head><title>t</title><style>\
         @font-face {{ font-family: Face; src: url({}) }} body, math {{ font-family: Face }}\
         </style></head><body>{displayed}<p>The value of {inline} is given.</p></body></html>",
        data_url(&MathFace::committed().sfnt)
    );
    let (builder, _) =
        DocumentBuilder::from_html(&markup, "", PageBox::new(612.0, 1008.0)).expect("a document");
    built("the mathematics fingerprint's page", builder)
}

/// **A page's mathematics is the same on every target** (FT-34,
/// `docs/design/math-extraction.md`): a page of formulas laid out from their
/// MathML, read off what it draws and again from the structure that states
/// them — each formula's box by its bits, its characters' places, its MathML
/// and its LaTeX — hashed. The reading compares boxes carried through the page's
/// transforms with multiples of the size they are set at, so a last-place
/// difference between targets that moved a formula's box is another hash, and
/// one that moved a token another tree. Before it hashes, it holds both readings
/// of every formula to the MathML it was laid out from, so a page that stops
/// being read fails rather than becomes the pin.
#[cfg(feature = "html")]
#[test]
fn page_mathematics_is_stable_across_targets() {
    use tinker_pdf::math::canonical;
    use tinker_pdf::{MathOptions, MathSource};

    let document = Document::open(page_of_formulas()).expect("it opens");
    assert_eq!(document.page_count(), 1, "one page holds them all");
    let page = document.page(0).expect("a page");
    let form = |markup: &str| canonical(markup).expect("well formed");
    let known: Vec<String> = PAGE_FORMULAS.into_iter().map(form).collect();

    let count = |record: &mut Vec<u8>, n: usize| {
        record.extend_from_slice(&(n as u64).to_be_bytes());
    };
    let mut record = Vec::new();
    for (source, hide_structure) in [(MathSource::Inferred, true), (MathSource::Stated, false)] {
        let zones = page.math(&MathOptions { hide_structure });
        let read: Vec<String> = zones
            .iter()
            .map(|zone| form(&zone.mathml().expect("a tree")))
            .collect();
        assert_eq!(read, known, "{source:?}");
        count(&mut record, zones.len());
        for zone in &zones {
            assert_eq!((zone.source, &zone.warnings[..]), (source, &[][..]));
            record.push(u8::from(zone.display));
            for (x, y) in [zone.quad.ul, zone.quad.ur, zone.quad.ll, zone.quad.lr] {
                record.extend_from_slice(&x.to_bits().to_be_bytes());
                record.extend_from_slice(&y.to_bits().to_be_bytes());
            }
            count(&mut record, zone.chars.len());
            for at in &zone.chars {
                for n in [at.block, at.line, at.char] {
                    count(&mut record, n);
                }
            }
            for written in [zone.mathml(), zone.latex()] {
                let written = written.expect("a tree");
                count(&mut record, written.len());
                record.extend_from_slice(written.as_bytes());
            }
        }
    }
    let hash = sha(&record);
    assert_eq!(
        hash, PAGE_MATHEMATICS,
        "the page's formulas are not what they were. If two targets disagree, \
         this is a determinism bug; if the layout or the reading changed on \
         purpose, read the formulas first, then paste:\n\n\
         const PAGE_MATHEMATICS: &str = \"{hash}\";\n"
    );
}

// ---- the image listing (FT-28) ------------------------------------------------

/// What `the_image_listing_is_stable_across_targets` hashes: the placements,
/// paths and opacity channel its page's images list, recorded from the first
/// target it runs on, which prints the line to paste, and held on every
/// other.
const IMAGE_LISTING: &str = "096b517973ce60c85211b174c0ae3fbbfdccc97992d4119183e9750b1d6e763d";

/// T.800 J.10's 1 by 9 codestream — the filters crate's committed
/// `annex-j10.j2c`, read beside the facade's manifest, where the
/// `wasm32-wasip1` runner grants it — in a JP2 whose four-column `pclr` maps
/// its one component through 256 entries, entry `i` being
/// `(i, 255 − i, i / 2, 3i mod 256)`, and whose `cdef` types the fourth
/// channel `kind`: 1 opacity, 2 premultiplied opacity (T.800 I.5.3.4 to
/// I.5.3.6).
fn j10_with_opacity(kind: u16) -> Vec<u8> {
    let codestream = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../tinker-pdf-filters/tests/jpx/annex-j10.j2c"
    ))
    .expect("T.800 J.10's codestream");
    let jp2_box = |name: &[u8; 4], body: &[u8]| {
        let mut out = u32::try_from(body.len() + 8)
            .expect("a small box")
            .to_be_bytes()
            .to_vec();
        out.extend_from_slice(name);
        out.extend_from_slice(body);
        out
    };
    let mut pclr = vec![0x01, 0x00, 4, 7, 7, 7, 7]; // NE = 256, NPC = 4, 8-bit unsigned
    for i in 0..=255u8 {
        pclr.extend_from_slice(&[i, 255 - i, i / 2, i.wrapping_mul(3)]);
    }
    let cmap: Vec<u8> = (0..4u8).flat_map(|column| [0, 0, 1, column]).collect();
    let mut cdef = 4u16.to_be_bytes().to_vec();
    for (channel, typ, association) in [(0u16, 0u16, 1u16), (1, 0, 2), (2, 0, 3), (3, kind, 0)] {
        for field in [channel, typ, association] {
            cdef.extend_from_slice(&field.to_be_bytes());
        }
    }
    let mut ihdr = 9u32.to_be_bytes().to_vec();
    ihdr.extend_from_slice(&1u32.to_be_bytes());
    ihdr.extend_from_slice(&[0, 1, 7, 7, 0, 0]);
    let mut header = jp2_box(b"ihdr", &ihdr);
    header.extend(jp2_box(b"colr", &[1, 0, 0, 0, 0, 0, 16])); // EnumCS 16, sRGB
    header.extend(jp2_box(b"pclr", &pclr));
    header.extend(jp2_box(b"cmap", &cmap));
    header.extend(jp2_box(b"cdef", &cdef));
    let mut file = vec![0, 0, 0, 12, b'j', b'P', b' ', b' ', 0x0D, 0x0A, 0x87, 0x0A];
    file.extend(jp2_box(b"ftyp", b"jp2 \0\0\0\0jp2 "));
    file.extend(jp2_box(b"jp2h", &header));
    file.extend(jp2_box(b"jp2c", &codestream));
    file
}

/// The page the image listing's fingerprint reads, built here: one grey
/// image drawn on every path a placement has — the page's content under a
/// turned CTM, a tiling pattern's cell through the pattern's `/Matrix`, a
/// soft mask's group through `/G`'s `/Matrix` at the CTM of the `gs` that
/// installs it, and a stamp's appearance turned by its `/Matrix` and fitted
/// onto a `/Rect` of fractional size, second in `/Annots` — and J.10's
/// codestream in a JP2 whose `cdef` types a premultiplied opacity channel,
/// under `/SMaskInData 2`.
fn image_listing_page() -> Vec<u8> {
    let content = b"q 0.866025 0.5 -0.5 0.866025 30 20 cm 12 0 0 9 0 0 cm /Im0 Do Q\n\
        /Pattern cs /P0 scn 0 0 60 60 re f\n\
        q 1.25 0 0 0.75 5 6 cm /GS0 gs Q\n\
        q 0.3 0 0 2.7 150 10 cm /Jp Do Q\n";
    classic(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 160] /Contents 4 0 R \
          /Annots [null 9 0 R] /Resources << /XObject << /Im0 5 0 R /Jp 11 0 R >> \
          /Pattern << /P0 6 0 R >> /ExtGState << /GS0 7 0 R >> >> >>"
            .to_vec(),
        stream_object("", content),
        stream_object(
            "/Type /XObject /Subtype /Image /Width 3 /Height 2 /ColorSpace /DeviceGray \
             /BitsPerComponent 8",
            &[0x10, 0x30, 0x50, 0x70, 0x90, 0xB0],
        ),
        stream_object(
            "/Type /Pattern /PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 10 10] \
             /XStep 10.5 /YStep 12.25 /Matrix [0.5 0.25 -0.25 0.5 3 4] \
             /Resources << /XObject << /Im0 5 0 R >> >>",
            b"q 7 0 0 5 1 1 cm /Im0 Do Q",
        ),
        b"<< /Type /ExtGState /SMask << /Type /Mask /S /Luminosity /G 8 0 R >> >>".to_vec(),
        stream_object(
            "/Type /XObject /Subtype /Form /BBox [0 0 100 100] /Matrix [1.5 0 0.3 1.2 7 9] \
             /Group << /S /Transparency /CS /DeviceGray >> \
             /Resources << /XObject << /Im0 5 0 R >> >>",
            b"q 4 0 0 3 2 1 cm /Im0 Do Q",
        ),
        b"<< /Type /Annot /Subtype /Stamp /Rect [10.5 100.25 41.75 140.125] \
          /AP << /N 10 0 R >> >>"
            .to_vec(),
        stream_object(
            "/Type /XObject /Subtype /Form /BBox [0 0 3 7] /Matrix [0 1 -1 0 0 0] \
             /Resources << /XObject << /Im0 5 0 R >> >>",
            b"q 3 0 0 7 0 0 cm /Im0 Do Q",
        ),
        stream_object(
            "/Type /XObject /Subtype /Image /Width 1 /Height 9 /Filter /JPXDecode \
             /SMaskInData 2",
            &j10_with_opacity(2),
        ),
    ])
}

/// A page's image listing as bytes: each image's reference, name, geometry
/// and depth, every placement's numbers by their bits, every path with what
/// it names, and the opacity channel's samples with what `cdef` and
/// `/SMaskInData` say of it — every count as eight bytes, so a 32-bit target
/// writes what a 64-bit one does.
fn listing_bytes(images: &[tinker_pdf::PageImage]) -> Vec<u8> {
    let mut out = Vec::new();
    let count = |out: &mut Vec<u8>, value: usize| {
        out.extend_from_slice(&u64::try_from(value).expect("a count").to_be_bytes());
    };
    let reference = |out: &mut Vec<u8>, at: tinker_pdf::ObjRef| {
        out.extend_from_slice(&at.num.to_be_bytes());
        out.extend_from_slice(&at.gen.to_be_bytes());
    };
    count(&mut out, images.len());
    for image in images {
        match image.reference {
            Some(at) => {
                out.push(1);
                reference(&mut out, at);
            }
            None => out.push(0),
        }
        count(&mut out, image.name.len());
        out.extend_from_slice(&image.name);
        out.extend_from_slice(&image.width.to_be_bytes());
        out.extend_from_slice(&image.height.to_be_bytes());
        out.push(image.bits_per_component);
        out.push(image.components);
        count(&mut out, image.placements.len());
        for value in image.placements.iter().flatten() {
            out.extend_from_slice(&value.to_bits().to_be_bytes());
        }
        count(&mut out, image.paths.len());
        for path in &image.paths {
            match *path {
                tinker_pdf::ImagePath::Content => out.push(0),
                tinker_pdf::ImagePath::TilingCell {
                    pattern,
                    xstep,
                    ystep,
                } => {
                    out.push(1);
                    reference(&mut out, pattern);
                    out.extend_from_slice(&xstep.to_bits().to_be_bytes());
                    out.extend_from_slice(&ystep.to_bits().to_be_bytes());
                }
                tinker_pdf::ImagePath::SoftMask { group } => {
                    out.push(2);
                    reference(&mut out, group);
                }
                tinker_pdf::ImagePath::Annotation { index } => {
                    out.push(3);
                    count(&mut out, index);
                }
                other => {
                    out.push(4);
                    let named = format!("{other:?}");
                    count(&mut out, named.len());
                    out.extend_from_slice(named.as_bytes());
                }
            }
        }
        match &image.opacity {
            Some(opacity) => {
                out.push(1);
                count(&mut out, opacity.samples.len());
                out.extend_from_slice(&opacity.samples);
                out.push(u8::from(opacity.premultiplied));
                match opacity.smask_in_data {
                    Some(value) => {
                        out.push(1);
                        out.extend_from_slice(&value.to_be_bytes());
                    }
                    None => out.push(0),
                }
            }
            None => out.push(0),
        }
    }
    out
}

/// **The image listing is the same on every target** (FT-28.6, K-07): what
/// `Page::images()` lists for a page drawing one image on every path a
/// placement has — the content, a tiling pattern's cell, a soft mask's group
/// and an annotation's appearance, each through transforms that are not
/// whole — and a JPEG 2000 image with an opacity channel: every placement's
/// numbers by their bits, every path, and the channel's samples, hashed to a
/// committed value. A placement is a product of matrices — the content's, a
/// cell's and a group's `/Matrix`, 12.5.5's fit onto `/Rect` — so a
/// last-place difference between targets is another hash. Before it hashes,
/// it holds the list to its two images, the grey one's four paths in the
/// order drawn and the channel to the palette's fourth column over J.10.5's
/// samples, so a page that stops listing fails rather than becomes the pin.
#[test]
fn the_image_listing_is_stable_across_targets() {
    let document = Document::open(image_listing_page()).expect("it opens");
    let images = document.page(0).expect("a page").images();
    assert_eq!(images.len(), 2, "{images:#?}");
    let (grey, jpx) = (&images[0], &images[1]);
    assert!(
        matches!(
            grey.paths.as_slice(),
            [
                tinker_pdf::ImagePath::Content,
                tinker_pdf::ImagePath::TilingCell { .. },
                tinker_pdf::ImagePath::SoftMask { .. },
                tinker_pdf::ImagePath::Annotation { index: 1 },
            ]
        ),
        "{:?}",
        grey.paths
    );
    assert_eq!(grey.placements.len(), 4);
    assert_eq!(jpx.paths, [tinker_pdf::ImagePath::Content]);
    let opacity = jpx.opacity.as_ref().expect("cdef types an opacity");
    assert_eq!(
        opacity.samples,
        [47, 53, 56, 59, 32, 35, 32, 50, 71],
        "3 × 101, 103, 104, 105, 96, 97, 96, 102 and 109, modulo 256"
    );
    assert!(opacity.premultiplied, "cdef's type 2");
    assert_eq!(opacity.smask_in_data, Some(2));

    let hash = sha(&listing_bytes(&images));
    assert_eq!(
        hash, IMAGE_LISTING,
        "the page's image listing is not what it was. If two targets \
         disagree, this is a determinism bug; if the listing changed on \
         purpose, read it first, then paste:\n\n\
         const IMAGE_LISTING: &str = \"{hash}\";\n"
    );
}

// ---- the image files (FT-29) ------------------------------------------------------

/// What `image_files_are_stable_across_targets` hashes: the file
/// `Page::image_files` hands back for each image of its page, with each
/// placement's resolution, recorded from the first target it runs on, which
/// prints the line to paste, and held on every other.
const IMAGE_FILES: &str = "9a9d852fadda1329d0670a77625f96b82022da1ad06671a7d0b889c6756b0db6";

/// The page the image files' fingerprint reads, built here — the
/// `wasm32-wasip1` leg reads only J.10's codestream, where its runner grants
/// it — holding one image of each kind a file is: a JPEG (`grey_jpeg`), a
/// JP2 whose `cdef` types an opacity channel (J.10's codestream), a G4 fax
/// this engine's encoder wrote, T.88 Annex H.1's second page as JBIG2, and
/// PNGs of a grey, an RGB, an indexed, an ICC-based and a soft-masked image.
/// Each is placed through a transform of its own, most of them turned,
/// skewed or mirrored, and the grey one twice, so each resolution is a
/// square root and a quotient, and the fax's TIFF carries its first.
fn image_files_page() -> Vec<u8> {
    let fax = tinker_pdf_filters::ccitt_g4_encode(&tinker_pdf_filters::CcittSource {
        columns: 8,
        rows: 3,
        black_is_1: false,
        stride: 1,
        end_of_block: true,
        data: &[0b1111_0000, 0b0000_1111, 0b1010_1010],
    })
    .expect("the fax encodes");
    let content = b"q 13.3 4.1 -2.2 9.7 10 10 cm /Jpeg Do Q\n\
        q 0.6 0.8 -7.2 5.4 40 10 cm /Jp2 Do Q\n\
        q 7 3 -1 5 60 10 cm /Fax Do Q\n\
        q 25.6 0 3.5 22.4 80 10 cm /Jbig2 Do Q\n\
        q 9 0 0 6 10 50 cm /Grey Do Q q -4.5 0 0 3 40 50 cm /Grey Do Q\n\
        q 6.25 1.5 -1.5 6.25 60 50 cm /Rgb Do Q\n\
        q 11 0 2.75 5.5 80 50 cm /Palette Do Q\n\
        q 0 7.5 -3.75 0 120 50 cm /Icc Do Q\n\
        q 8.8 -2.2 2.2 8.8 130 50 cm /Masked Do Q\n";
    classic(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 160 80] /Contents 4 0 R \
          /Resources << /XObject << /Jpeg 5 0 R /Jp2 6 0 R /Fax 7 0 R /Jbig2 8 0 R \
          /Grey 9 0 R /Rgb 10 0 R /Palette 11 0 R /Icc 12 0 R /Masked 13 0 R >> >> >>"
            .to_vec(),
        stream_object("", content),
        stream_object(
            "/Type /XObject /Subtype /Image /Width 16 /Height 8 /ColorSpace /DeviceGray \
             /BitsPerComponent 8 /Filter /DCTDecode",
            &grey_jpeg(16, 8),
        ),
        stream_object(
            "/Type /XObject /Subtype /Image /Width 1 /Height 9 /Filter /JPXDecode",
            &j10_with_opacity(1),
        ),
        stream_object(
            "/Type /XObject /Subtype /Image /Width 8 /Height 3 /ColorSpace /DeviceGray \
             /BitsPerComponent 1 /Filter /CCITTFaxDecode \
             /DecodeParms << /K -1 /Columns 8 /Rows 3 >>",
            &fax,
        ),
        stream_object(
            "/Type /XObject /Subtype /Image /Width 64 /Height 56 /ColorSpace /DeviceGray \
             /BitsPerComponent 1 /Filter /JBIG2Decode",
            &ANNEX_H_PAGE_2,
        ),
        stream_object(
            "/Type /XObject /Subtype /Image /Width 3 /Height 2 /ColorSpace /DeviceGray \
             /BitsPerComponent 8",
            &[0x00, 0x40, 0x80, 0xC0, 0xE0, 0xFF],
        ),
        stream_object(
            "/Type /XObject /Subtype /Image /Width 2 /Height 2 /ColorSpace /DeviceRGB \
             /BitsPerComponent 8",
            &[255, 0, 0, 0, 255, 0, 0, 0, 255, 9, 8, 7],
        ),
        stream_object(
            "/Type /XObject /Subtype /Image /Width 4 /Height 2 /BitsPerComponent 2 \
             /ColorSpace [/Indexed /DeviceRGB 3 <FF0000 00FF00 0000FF 808080>]",
            &[0b0001_1011, 0b1110_0100],
        ),
        stream_object(
            "/Type /XObject /Subtype /Image /Width 2 /Height 1 /BitsPerComponent 8 \
             /ColorSpace [/ICCBased 14 0 R]",
            &[10, 20, 30, 200, 210, 220],
        ),
        stream_object(
            "/Type /XObject /Subtype /Image /Width 2 /Height 2 /ColorSpace /DeviceRGB \
             /BitsPerComponent 8 /SMask 15 0 R",
            &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12],
        ),
        stream_object("/N 3", &icc_rgb_profile()),
        stream_object(
            "/Type /XObject /Subtype /Image /Width 2 /Height 2 /ColorSpace /DeviceGray \
             /BitsPerComponent 8",
            &[255, 170, 85, 0],
        ),
    ])
}

/// A page's image files as bytes: for each image of the list, each
/// placement's resolution by its bits, then the file — its kind, its bytes
/// and what it does not carry — or the refusal, every count as eight bytes,
/// so a 32-bit target writes what a 64-bit one does.
fn image_files_bytes(
    images: &[tinker_pdf::PageImage],
    files: &[Result<tinker_pdf::ImageFile, tinker_pdf::ImageFileRefusal>],
) -> Vec<u8> {
    let mut out = Vec::new();
    let count = |out: &mut Vec<u8>, value: usize| {
        out.extend_from_slice(&u64::try_from(value).expect("a count").to_be_bytes());
    };
    let text = |out: &mut Vec<u8>, value: &str| {
        count(out, value.len());
        out.extend_from_slice(value.as_bytes());
    };
    count(&mut out, images.len());
    for (image, file) in images.iter().zip(files) {
        count(&mut out, image.resolutions.len());
        for resolution in &image.resolutions {
            match resolution {
                Some((across, up)) => {
                    out.push(1);
                    out.extend_from_slice(&across.to_bits().to_be_bytes());
                    out.extend_from_slice(&up.to_bits().to_be_bytes());
                }
                None => out.push(0),
            }
        }
        match file {
            Ok(file) => {
                out.push(1);
                text(&mut out, &format!("{:?}", file.kind));
                count(&mut out, file.bytes.len());
                out.extend_from_slice(&file.bytes);
                count(&mut out, file.not_carried.len());
                for what in &file.not_carried {
                    text(&mut out, &format!("{what:?}"));
                }
            }
            Err(why) => {
                out.push(0);
                text(&mut out, &format!("{why:?}"));
            }
        }
    }
    out
}

/// **An image's file is the same bytes on every target** (FT-29.9, K-07): the
/// file `Page::image_files` hands back for each image of a page holding one
/// of each kind — a JPEG, a JP2, a G4 fax, a JBIG2 image, and grey, RGB,
/// indexed, ICC-based and soft-masked PNGs — with each placement's
/// resolution, hashed to a committed value. A resolution is a square root
/// and a quotient, the fax's TIFF writes its first as a rational, a JBIG2
/// file frames the stream's segments, and a PNG is this engine's own deflate
/// over its rows, so a last-place difference or a width assumption between
/// targets is another hash. Before it hashes, it holds each file to its
/// kind, the passed-through ones to their codec's input, each PNG to its
/// signature, and every placement to a resolution, so a page whose files
/// stop being written fails rather than becomes the pin.
#[test]
fn image_files_are_stable_across_targets() {
    let document = Document::open(image_files_page()).expect("it opens");
    let page = document.page(0).expect("a page");
    let images = page.images();
    let files = page.image_files();
    assert_eq!(images.len(), 9, "{images:#?}");
    assert_eq!(files.len(), 9);
    use tinker_pdf::ImageFileKind as Kind;
    let kinds: Vec<Kind> = files
        .iter()
        .map(|file| {
            file.as_ref()
                .map(|file| file.kind)
                .expect("every image has a file")
        })
        .collect();
    assert_eq!(
        kinds,
        [
            Kind::Jpeg,
            Kind::Jp2,
            Kind::Tiff,
            Kind::Jbig2,
            Kind::Png,
            Kind::Png,
            Kind::Png,
            Kind::Png,
            Kind::Png
        ]
    );
    let bytes = |at: usize| &files[at].as_ref().expect("a file").bytes;
    assert_eq!(*bytes(0), grey_jpeg(16, 8), "the JPEG as it stands");
    assert_eq!(*bytes(1), j10_with_opacity(1), "the JP2 as it stands");
    assert!(bytes(2).starts_with(b"II*\0"), "a little-endian TIFF");
    assert!(
        bytes(3).starts_with(&[0x97, b'J', b'B', b'2', 0x0D, 0x0A, 0x1A, 0x0A]),
        "T.88 D.4.1's identification string"
    );
    for at in 4..9 {
        assert!(bytes(at).starts_with(&PNG_SIGNATURE), "image {at}");
    }
    assert!(
        files[8].as_ref().expect("a file").not_carried.is_empty(),
        "the soft mask is the PNG's alpha"
    );
    assert!(
        images
            .iter()
            .all(|image| !image.resolutions.is_empty()
                && image.resolutions.iter().all(Option::is_some)),
        "every placement has a resolution"
    );
    assert_eq!(
        images[4].resolutions.len(),
        2,
        "the grey image is drawn twice"
    );

    let hash = sha(&image_files_bytes(&images, &files));
    assert_eq!(
        hash, IMAGE_FILES,
        "the page's image files are not what they were. If two targets \
         disagree, this is a determinism bug; if a file changed on purpose, \
         read it first, then paste:\n\n\
         const IMAGE_FILES: &str = \"{hash}\";\n"
    );
}

// ---- the JPEG 2000 encoder (ED-26.15) ---------------------------------------------

/// What `jpx_encoding_is_stable_across_targets` hashes: the file
/// `tinker_pdf_filters::jpx_encode` writes for each of [`jpx_encodes`], by its
/// name, recorded from the first target it runs on, which prints the lines to
/// paste, and held on every other.
const JPX_ENCODINGS: [(&str, &str); 2] = [
    (
        "reversible",
        "15ba5ea32888213ad8d8d676c523fc6185be4d60d272859daa938dc4d67c8d84",
    ),
    (
        "irreversible",
        "e5373f030566bdf5f2c829ec0c58f0e4b04c82d89fe9a0e8e224e7ab8c6bf912",
    ),
];

/// The size of the picture each of [`jpx_encodes`] writes.
const JPX_PICTURE: (u32, u32) = (75, 58);

/// One picture the encoder's fingerprint writes, and how.
struct JpxEncode {
    name: &'static str,
    components: u16,
    precision: u8,
    options: tinker_pdf_filters::JpxOptions,
    /// The furthest a decoded sample may stand from the picture's.
    within: u32,
}

/// A 5/3 and a 9/7 encode, each over four tiles of an image off the grid's
/// origin, in three quality layers and a position progression. Between them
/// they take both component transforms, precincts, a subsampled component,
/// steps with a mantissa and the JP2 file's boxes, at eight bits a sample and
/// at sixteen.
fn jpx_encodes() -> [JpxEncode; 2] {
    use tinker_pdf_filters::{
        JpxCoding, JpxContainer, JpxGrid, JpxOptions, JpxProgression, JpxStep, JpxSteps,
    };
    let grid = JpxGrid {
        image_offset: (5, 3),
        tile_size: Some((40, 32)),
        tile_offset: (2, 1),
    };
    // Each step between two and four of the 65 536 a sample can be: the lowest
    // sub-band's exponent, then those of HL, LH and HH at each resolution,
    // whose gains of a bit and two (T.800 Table E.1) the exponent takes back.
    let steps = (0..10u16).map(|band| JpxStep {
        exponent: match band {
            0 => 15,
            _ => [16, 16, 17][usize::from(band - 1) % 3],
        },
        mantissa: 197 * band,
    });
    [
        JpxEncode {
            name: "reversible",
            components: 3,
            precision: 8,
            options: JpxOptions {
                coding: JpxCoding::Reversible,
                component_transform: true,
                levels: 3,
                code_block: (4, 4),
                precincts: vec![(3, 3), (4, 3), (4, 5), (5, 5)],
                progression: JpxProgression::Rpcl,
                layers: vec![2_500, 5_000],
                grid,
                container: JpxContainer::Jp2,
                ..JpxOptions::default()
            },
            within: 0,
        },
        JpxEncode {
            name: "irreversible",
            components: 4,
            precision: 16,
            options: JpxOptions {
                coding: JpxCoding::Irreversible(JpxSteps::Expounded(steps.collect())),
                component_transform: true,
                levels: 3,
                code_block: (5, 4),
                progression: JpxProgression::Pcrl,
                layers: vec![4_000, 9_000],
                grid,
                subsampling: vec![(1, 1), (1, 1), (1, 1), (2, 2)],
                ..JpxOptions::default()
            },
            // Eight times the four no step reaches.
            within: 32,
        },
    ]
}

/// The samples of a picture of [`JPX_PICTURE`]'s size, interleaved: a ramp at a
/// slope of its own in each component, turned over inside a rectangle whose
/// edges every sub-band sees, under noise of a thirty-second of the range from
/// a fixed sequence.
fn jpx_picture(components: u16, precision: u8) -> Vec<u32> {
    let (width, height) = JPX_PICTURE;
    let components = u32::from(components);
    let most = (1u32 << precision) - 1;
    let mut noise = 0x2545_F491u32;
    let mut samples = Vec::new();
    for y in 0..height {
        for x in 0..width {
            for component in 0..components {
                noise ^= noise << 13;
                noise ^= noise >> 17;
                noise ^= noise << 5;
                let along = x * (component + 1) + y * (components - component);
                let ramp = along * most / ((width + height) * components);
                let turned = (20..50).contains(&x) && (13..37).contains(&y);
                let value = if turned { most - ramp } else { ramp };
                samples.push((value + (noise >> 8) % (most / 32 + 1)).min(most));
            }
        }
    }
    samples
}

/// **The JPEG 2000 encoder writes the same bytes on every target** (ED-26.15,
/// K-07): the file `jpx_encode` writes for each of [`jpx_encodes`], hashed to
/// its committed value. Everything between a sample and a byte is integer
/// arithmetic — the component transforms, the wavelets, the quantiser, the
/// coder's interval, each layer's choice of coding passes — and nothing holds
/// the filters crate to that but this, so a width assumption or a rounding a
/// target makes for itself is another hash. Before it hashes, it holds the
/// budgets to leave the last layer passes of its own and the decode of each
/// file to its picture, the 5/3's to every sample and the 9/7's to near every
/// one and not all, so an encoder that stops writing the picture fails rather
/// than becomes the pin.
#[test]
fn jpx_encoding_is_stable_across_targets() {
    use tinker_pdf_filters::{jpx_decode, jpx_encode, JpxColour, JpxSource, Limits};
    let (width, height) = JPX_PICTURE;
    let mut moved = String::new();
    for (encode, (name, pinned)) in jpx_encodes().iter().zip(JPX_ENCODINGS) {
        assert_eq!(encode.name, name);
        let deep = encode.precision > 8;
        let picture = jpx_picture(encode.components, encode.precision);
        let data: Vec<u8> = picture
            .iter()
            .flat_map(|sample| sample.to_be_bytes()[if deep { 2 } else { 3 }..].to_vec())
            .collect();
        let written = jpx_encode(
            &JpxSource {
                width,
                height,
                components: encode.components,
                precision: encode.precision,
                signed: false,
                colour: JpxColour::Srgb,
                stride: data.len() / height as usize,
                data: &data,
            },
            &encode.options,
        )
        .expect("the picture encodes");
        let budget = encode.options.layers.last().expect("a budget");
        assert!(
            written.len() as u64 > *budget,
            "{name}: {} bytes leave nothing past a budget of {budget}",
            written.len()
        );

        let mut warnings = Vec::new();
        let decoded = jpx_decode(&written, &Limits::new(1 << 20), &mut warnings)
            .expect("what the encoder writes decodes");
        assert!(warnings.is_empty(), "{name}: {warnings:?}");
        assert_eq!((decoded.width, decoded.height), (width, height));
        assert_eq!(decoded.samples.len(), data.len(), "{name}");
        let read = decoded.samples.chunks(if deep { 2 } else { 1 }).map(|at| {
            at.iter()
                .fold(0u32, |sample, byte| sample << 8 | u32::from(*byte))
        });
        let (left, top) = encode.options.grid.image_offset;
        let mut furthest = 0;
        for (at, (sample, read)) in picture.iter().zip(read).enumerate() {
            let pixel = at as u32 / u32::from(encode.components);
            let component = at % usize::from(encode.components);
            let apart = encode.options.subsampling.get(component);
            let (across, down) = apart.copied().unwrap_or((1, 1));
            // A subsampled component holds the points its separations divide,
            // and its decode repeats them over the rest.
            if (left + pixel % width) % u32::from(across) == 0
                && (top + pixel / width) % u32::from(down) == 0
            {
                furthest = furthest.max(sample.abs_diff(read));
            }
        }
        assert!(
            furthest <= encode.within && (furthest == 0) == (encode.within == 0),
            "{name}: a sample {furthest} from the picture's, of {}",
            encode.within
        );

        let hash = sha(&written);
        if hash != pinned {
            moved.push_str(&format!("    (\"{name}\", \"{hash}\"),\n"));
        }
    }
    assert!(
        moved.is_empty(),
        "the JPEG 2000 encoder's output is not what it was. If two targets \
         disagree, this is a determinism bug -- find the arithmetic that is not \
         target-stable, do not update the pin. If the encoder writes something \
         else on purpose, `tinker-pdf-filters`' `tests/jpx_encode.rs` holds what \
         it writes now; then paste into `JPX_ENCODINGS`:\n\n{moved}"
    );
}

// ---- the Brotli encoder (FO-18.1) --------------------------------------------------

/// What `brotli_encoding_is_stable_across_targets` hashes: the stream
/// `tinker_pdf_filters::brotli_compress` writes for [`brotli_input`] at each
/// level, recorded from the first target it runs on, which prints the lines to
/// paste, and held on every other.
const BROTLI_ENCODINGS: [&str; 3] = [
    "614ea91b78cbf08852b4f1dae50c411b205bc22aa6bec75adc2088621a3feb39",
    "4d00f4d343f3d6495d47da68384178676d48df87127c3a72f8da4aa83e907691",
    "45e6f5baf5901088d03dd0010f8afe4339d00cfa760dca5a34ba77488cfeaa97",
];

/// Bytes that put every part of the encoder to work: a content stream's
/// operators, sentences of the words the format's own dictionary holds, one
/// byte repeated to past the end of the first meta-block, bytes no code
/// shortens, records that differ in a count, and the operators' start again
/// from across all of it.
fn brotli_input() -> Vec<u8> {
    let mut state = 0x2545_F491u32;
    let mut next = |bound: u32| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        (state >> 8) % bound
    };
    let mut out = Vec::new();
    let (mut x, mut y) = (7200, 72_000);
    while out.len() < 5000 {
        x += next(900);
        if x > 54_000 {
            (x, y) = (7200, y - 1350);
        }
        let at = format!("{}.{:02} {}.{:02}", x / 100, x % 100, y / 100, y % 100);
        let operator = match next(3) {
            0 => format!("{at} m\n"),
            1 => format!("{at} l S\n"),
            _ => format!("1 0 0 1 {at} Tm ({}) Tj\n", next(1000)),
        };
        out.extend_from_slice(operator.as_bytes());
    }
    let words = ["the", "information", "of", "their", "Government", "with"];
    while out.len() < 8000 {
        let word = words[next(words.len() as u32) as usize];
        let ends = [" ", ", ", ". The ", " and ", "=\""][next(5) as usize];
        out.extend_from_slice(word.as_bytes());
        out.extend_from_slice(ends.as_bytes());
    }
    out.resize((1 << 18) + 500, 0x20);
    for _ in 0..3000 {
        out.push(next(256) as u8);
    }
    for record in 0..800u16 {
        out.push(1);
        out.extend_from_slice(&(record * 37).to_be_bytes());
        out.push(0);
    }
    out.extend_from_within(..2000);
    out
}

/// **The Brotli encoder writes the same bytes on every target** (FO-18.1,
/// K-07): the stream of [`brotli_input`] at each level, hashed to its
/// committed value. What a command, a literal and a split are worth is worked
/// out in sixty-five-thousandths of a bit, by integer arithmetic over a table
/// of logarithms integer arithmetic made, and nothing holds the filters crate
/// to that but this, so a width assumption, or an order a target gives two
/// equal prices, is another hash. Before it hashes, it holds each stream to
/// decode to its input and a slower level to write less, so an encoder that
/// stops writing the input fails rather than becomes the pin.
#[test]
fn brotli_encoding_is_stable_across_targets() {
    use tinker_pdf_filters::{brotli_compress, brotli_decode, BrotliLevel, Limits};
    let input = brotli_input();
    let mut moved = String::new();
    let mut last = input.len();
    for (level, pinned) in BrotliLevel::ALL.into_iter().zip(BROTLI_ENCODINGS) {
        let written = brotli_compress(&input, level);
        let decoded = brotli_decode(&written, &Limits::new(input.len()));
        assert!(
            decoded.is_ok_and(|decoded| decoded == input),
            "{level:?}: the stream decodes to something else"
        );
        assert!(
            written.len() < last,
            "{level:?}: {} bytes, against {last} of the level before",
            written.len()
        );
        last = written.len();
        let hash = sha(&written);
        if hash != pinned {
            moved.push_str(&format!("    \"{hash}\",\n"));
        }
    }
    assert!(
        moved.is_empty(),
        "the Brotli encoder's output is not what it was. If two targets \
         disagree, this is a determinism bug -- find the arithmetic that is not \
         target-stable, do not update the pin. If the encoder writes something \
         else on purpose, `tinker-pdf-filters`' `brotli_encode/tests.rs` holds \
         what it writes now; then paste into `BROTLI_ENCODINGS`:\n\n{moved}"
    );
}

// ---- the JPEG encoder (ED-28.4) ----------------------------------------------------

/// What `jpeg_encoding_is_stable_across_targets` hashes: the datastream
/// `tinker_pdf_filters::jpeg_encode` writes for each of [`jpeg_encodes`], by its
/// name, recorded from the first target it runs on, which prints the lines to
/// paste, and held on every other.
const JPEG_ENCODINGS: [(&str, &str); 3] = [
    (
        "baseline",
        "0f629cd72345aeac9db5ce65732c8300d03e024d901581360b6b8b317e4f7314",
    ),
    (
        "progressive",
        "187e298673044d6e0058e7bcab92be5f567aa7c27e09a45863367d97a57be608",
    ),
    (
        "progressive grey",
        "ec684c7bcb68cb03e5b2ce971ea383b733ab85656c4ebd70212cca14aa76b302",
    ),
];

/// The size of the picture each of [`jpeg_encodes`] writes: a whole number of
/// MCUs on neither side.
const JPEG_PICTURE: (u32, u32) = (107, 74);

/// The encodes the fingerprint covers: the encoder's defaults, and progressive
/// frames on tables of each scan's own, in colour at 4:2:0 with a restart
/// interval and in grey, each under another preset.
fn jpeg_encodes() -> [(
    &'static str,
    tinker_pdf_filters::JpegSourceColour,
    tinker_pdf_filters::JpegOptions,
); 3] {
    use tinker_pdf_filters::{
        JpegHuffman, JpegOptions, JpegPreset, JpegProcess, JpegQuantisation, JpegSampling,
        JpegSourceColour,
    };
    let progressive = |preset| JpegOptions {
        quantisation: JpegQuantisation::Preset(preset),
        process: JpegProcess::Progressive,
        huffman: JpegHuffman::Optimised,
        ..JpegOptions::default()
    };
    [
        ("baseline", JpegSourceColour::Rgb, JpegOptions::default()),
        (
            "progressive",
            JpegSourceColour::Rgb,
            JpegOptions {
                sampling: JpegSampling::FourTwoZero,
                restart_interval: 9,
                ..progressive(JpegPreset::AnnexKHalved)
            },
        ),
        (
            "progressive grey",
            JpegSourceColour::Gray,
            progressive(JpegPreset::AnnexKQuartered),
        ),
    ]
}

/// The samples of a picture of [`JPEG_PICTURE`]'s size, interleaved: a ramp at a
/// slope of its own in each component, turned over inside a rectangle, under
/// noise that grows from left to right, so its blocks run from the nearly
/// empty to the full.
fn jpeg_picture(components: u8) -> Vec<u8> {
    let (width, height) = JPEG_PICTURE;
    let mut noise = 0x2545_F491u32;
    let mut samples = Vec::new();
    for y in 0..height {
        for x in 0..width {
            for component in 0..u32::from(components) {
                noise ^= noise << 13;
                noise ^= noise >> 17;
                noise ^= noise << 5;
                let ramp = 16 + (x * (component + 1) + 2 * y) % 180;
                let turned = (30..70).contains(&x) && (20..45).contains(&y);
                let value = if turned { 212 - ramp } else { ramp };
                samples.push((value + (noise >> 8) % (1 + x / 3)) as u8);
            }
        }
    }
    samples
}

/// **The JPEG encoder writes the same bytes on every target** (ED-28.4, K-07):
/// the datastream `jpeg_encode` writes for each of [`jpeg_encodes`], hashed to
/// its committed value. The colour transform, the forward DCT, the quantiser
/// and K.2's choice of codes are integer arithmetic, and nothing holds the
/// filters crate to that but this, so a width assumption, or an order a target
/// gives two equal counts, is another hash. Before it hashes, it holds a
/// progressive frame to decode to its baseline twin's samples, in fewer bytes
/// where it has no restart interval, and the twin to the picture, so an
/// encoder that stops writing the picture fails rather than becomes the pin.
#[test]
fn jpeg_encoding_is_stable_across_targets() {
    use tinker_pdf_filters::{
        jpeg_decode, jpeg_encode, JpegHuffman, JpegOptions, JpegProcess, JpegSource,
    };
    let (width, height) = JPEG_PICTURE;
    let mut moved = String::new();
    for ((name, colour, options), (pinned_name, pinned)) in
        jpeg_encodes().into_iter().zip(JPEG_ENCODINGS)
    {
        assert_eq!(name, pinned_name);
        let data = jpeg_picture(colour.components());
        let encode = |options: &JpegOptions| {
            let source = JpegSource {
                width,
                height,
                colour,
                stride: data.len() / height as usize,
                data: &data,
            };
            jpeg_encode(&source, options).expect("the picture encodes")
        };
        let samples = |written: &[u8]| {
            let image = jpeg_decode(written, 1 << 20).expect("what the encoder writes decodes");
            assert_eq!((image.width, image.height), (width, height));
            assert!(image.warnings.is_empty(), "{name}: {:?}", image.warnings);
            image.data
        };
        let written = encode(&options);
        let twin = encode(&JpegOptions {
            process: JpegProcess::Baseline,
            huffman: JpegHuffman::AnnexK,
            ..options
        });
        let read = samples(&twin);
        assert_eq!(read.len(), data.len(), "{name}");
        if options.process == JpegProcess::Progressive {
            assert_eq!(samples(&written), read, "{name}: its twin's samples");
            // An interval counts the MCUs of each scan, which are single blocks
            // in all but two of the scans, so its markers outweigh the tables
            // of a picture this size.
            if options.restart_interval == 0 {
                assert!(written.len() < twin.len(), "{name}: fewer bytes");
            }
        } else {
            assert_eq!(written, twin, "{name}: the default is baseline");
        }
        let apart = read
            .iter()
            .zip(&data)
            .map(|(a, b)| u64::from(a.abs_diff(*b)));
        let mean = apart.sum::<u64>() / data.len() as u64;
        assert!(mean < 12, "{name}: {mean} from the picture's samples");

        let hash = sha(&written);
        if hash != pinned {
            moved.push_str(&format!("    (\"{name}\", \"{hash}\"),\n"));
        }
    }
    assert!(
        moved.is_empty(),
        "the JPEG encoder's output is not what it was. If two targets disagree, \
         this is a determinism bug -- find the arithmetic that is not \
         target-stable, do not update the pin. If the encoder writes something \
         else on purpose, `tinker-pdf-filters`' `jpeg/encode/tests.rs` holds what \
         it writes now; then paste into `JPEG_ENCODINGS`:\n\n{moved}"
    );
}

// ---- the JBIG2 encoder (ED-27.7) ---------------------------------------------------

/// What `jbig2_encoding_is_stable_across_targets` hashes: the globals and the
/// page `tinker_pdf_filters::jbig2_page` writes [`jbig2_print`] as, by the name
/// of the coding, recorded from the first target it runs on, which prints the
/// lines to paste, and held on every other.
const JBIG2_ENCODINGS: [(&str, &str); 2] = [
    (
        "one region",
        "ac10b6224d228523b2a4f185fc7889efbabfdc760829811fddab75d3d63a26a7",
    ),
    (
        "symbols",
        "1fd096b2734ea57de28361fc94281d90d336b692c59c4cbfc497e46df63c6964",
    ),
];

/// The size of [`jbig2_print`], whose rows end inside a byte.
const JBIG2_PRINT: (u32, u32) = (403, 300);

/// A page with something for every part of the encoder, 1 for black: sixteen
/// letters in no order along lines, each a stem with a stroke of its own length
/// beside every row, so that each is one component and few are alike; a rule
/// through two of the lines; hatching, whose long lines are one shape that costs
/// a decoder too much to be a symbol; and dust.
fn jbig2_print() -> Vec<u8> {
    let (width, height) = JBIG2_PRINT;
    let mut state = 0x2545_F491u32;
    let mut next = |bound: u32| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        (state >> 8) % bound
    };
    let letters: Vec<Vec<u32>> = (0..16)
        .map(|letter| (0..8 + letter % 5).map(|_| next(9)).collect())
        .collect();
    let mut black = Vec::new();
    for top in (4..180).step_by(17) {
        let mut left = 5;
        while left + 9 < width {
            for (row, &reach) in letters[next(16) as usize].iter().enumerate() {
                black.extend((left..=left + reach).map(|x| (x, top + row as u32)));
            }
            left += 11 + next(3);
        }
    }
    black.extend((0..width / 2).flat_map(|x| [(x, 43), (x, 94)]));
    black.extend(
        (200..height)
            .flat_map(|y| (0..width).map(move |x| (x, y)))
            .filter(|(x, y)| (x + y) % 3 == 0),
    );
    black.extend((0..60).map(|_| (next(width), next(height))));

    let stride = width.div_ceil(8) as usize;
    let mut page = vec![0; stride * height as usize];
    for (x, y) in black {
        page[y as usize * stride + x as usize / 8] |= 0x80 >> (x % 8);
    }
    page
}

/// **The JBIG2 encoder writes the same bytes on every target** (ED-27.7, K-07):
/// what `jbig2_page` writes [`jbig2_print`] as, by each coding, hashed to its
/// committed value. Which shapes are symbols is weighed in 256ths of a bit by an
/// integer logarithm, and the coder's state is integers, and nothing holds the
/// filters crate to that but this, so a width assumption, or an order a target
/// gives two equal weights, is another hash. Before it hashes, it holds each to
/// decode to the page, and the symbols to be fewer bytes than the one region, so
/// an encoder that stops writing the page, or finding its letters, fails rather
/// than becomes the pin.
#[test]
fn jbig2_encoding_is_stable_across_targets() {
    use tinker_pdf_filters::{jbig2_decode, Jbig2PageCoding, Jbig2Params, Jbig2Raster};
    let (width, height) = JBIG2_PRINT;
    let print = jbig2_print();
    let raster = Jbig2Raster {
        width,
        height,
        stride: print.len() / height as usize,
        data: &print,
    };
    let mut moved = String::new();
    let mut last = usize::MAX;
    for (coding, (name, pinned)) in [
        Jbig2PageCoding::Generic,
        Jbig2PageCoding::Symbols { overhead: 0 },
    ]
    .into_iter()
    .zip(JBIG2_ENCODINGS)
    {
        let written = tinker_pdf_filters::jbig2_page(&raster, coding).expect("the print encodes");
        let params = Jbig2Params {
            globals: &written.globals,
            width,
            height,
            work_ceiling: Some(u64::from(width) * u64::from(height)),
        };
        let mut warnings = Vec::new();
        let page = jbig2_decode(&written.stream, &params, print.len(), &mut warnings);
        assert!(warnings.is_empty(), "{name}: {warnings:?}");
        assert!(
            page.is_ok_and(|page| page == print),
            "{name}: the page decodes to something else"
        );
        let bytes = [written.globals, written.stream].concat();
        assert!(
            bytes.len() < last,
            "{name}: {} bytes, against {last}",
            bytes.len()
        );
        last = bytes.len();

        let hash = sha(&bytes);
        if hash != pinned {
            moved.push_str(&format!("    (\"{name}\", \"{hash}\"),\n"));
        }
    }
    assert!(
        moved.is_empty(),
        "the JBIG2 encoder's output is not what it was. If two targets disagree, \
         this is a determinism bug -- find the arithmetic that is not \
         target-stable, do not update the pin. If the encoder writes something \
         else on purpose, `tinker-pdf-filters`' `jbig2/encode_symbols.rs` and \
         `tests/jbig2_annex_h.rs` hold what it writes now; then paste into \
         `JBIG2_ENCODINGS`:\n\n{moved}"
    );
}

// ---- resampling (ED-25.4) ------------------------------------------------------

/// What `image_resampling_is_stable_across_targets` hashes: the samples a save
/// leaves [`jpeg_picture`]'s RGB picture with under each filter, by its name,
/// recorded from the first target it runs on, which prints the lines to paste,
/// and held on every other.
const IMAGE_RESAMPLINGS: [(&str, &str); 3] = [
    (
        "box",
        "0d9041ef7c0a8df3557a53a30da87fe4019f54631c53ec40a3ea2cbc1d6e1eca",
    ),
    (
        "average",
        "b465e935f3ab066aabf25388889bdd261d3ce45e92fa9588a524563e44dda52b",
    ),
    (
        "bicubic",
        "d860ba40fd48d97bb3d72eecc50d44a41ec1087abd69b4f33fcbd81096271ea0",
    ),
];

/// **A save resamples an image to the same samples on every target**
/// (ED-25.4, K-07): a picture drawn 100 by 60 points and turned, so that how
/// large it is drawn is a square root, brought to 31 samples an inch by each
/// filter and hashed to its committed value. The size is IEEE 754 arithmetic
/// on the page's transform, a bicubic's weights a polynomial of a quotient,
/// and every sum an integer, so a multiply-add a target fuses or a width it
/// assumes is another hash. Before it hashes, it holds each image to the size
/// 31 to the inch allow, and to the picture's own mean, so a filter that stops
/// making the picture fails rather than becomes the pin.
#[test]
fn image_resampling_is_stable_across_targets() {
    use tinker_pdf::write::{save, SaveOptions};
    use tinker_pdf::{BilevelCodec, ContinuousCodec, ImagePolicy, ImageRecoding, Resampling};

    let (width, height) = JPEG_PICTURE;
    let picture = jpeg_picture(3);
    let source = classic(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 4 0 R \
          /Resources << /XObject << /Im 5 0 R >> >> >>"
            .to_vec(),
        // Turned by the angle whose cosine is 24/25: 96, 28 is 100 long, and
        // -16.8, 57.6 is 60.
        stream_object("", b"96 28 -16.8 57.6 50 50 cm /Im Do"),
        stream_object(
            &format!(
                "/Type /XObject /Subtype /Image /Width {width} /Height {height} \
                 /ColorSpace /DeviceRGB /BitsPerComponent 8"
            ),
            &picture,
        ),
    ]);
    let mean = |samples: &[u8]| {
        let sum: u64 = samples.iter().map(|sample| u64::from(*sample)).sum();
        sum / samples.len() as u64
    };
    let mut moved = String::new();
    for ((filter, size), (name, pinned)) in [
        // 77 and 88.8 to the inch: three by three.
        (Resampling::Box, (36, 25)),
        // 31 to the inch over 100 / 72 and 60 / 72 of one.
        (Resampling::Average, (43, 25)),
        (Resampling::Bicubic, (43, 25)),
    ]
    .into_iter()
    .zip(IMAGE_RESAMPLINGS)
    {
        let document = Document::open(source.clone()).expect("it opens");
        let recoding = ImageRecoding::new(ContinuousCodec::Keep, BilevelCodec::Keep)
            .with_max_ppi(31.0)
            .with_resampling(filter);
        let saved = save(
            &mut document.editor(),
            &SaveOptions {
                images: ImagePolicy::Recode(recoding),
                ..SaveOptions::default()
            },
        );
        written_support::rewritten("a rewrite of a resampled image", &source, &saved.bytes);
        let report = saved.images.report().expect("the pass was asked for");
        let done = report.recoded.first().expect("the picture was resampled");
        let written = Document::open(saved.bytes.clone()).expect("it opens");
        let image = written.image_samples(done.image).expect("samples");
        assert_eq!((image.width, image.height), size, "{name}");
        let apart = mean(&image.samples).abs_diff(mean(&picture));
        assert!(apart < 3, "{name}: {apart} from the picture's mean");

        let hash = sha(&image.samples);
        if hash != pinned {
            moved.push_str(&format!("    (\"{name}\", \"{hash}\"),\n"));
        }
    }
    assert!(
        moved.is_empty(),
        "what a save resamples a picture to is not what it was. If two targets \
         disagree, this is a determinism bug -- find the arithmetic that is not \
         target-stable, do not update the pin. If a filter computes something \
         else on purpose, `src/resample.rs`' tests and `image_recode.rs` hold what \
         it computes now; then paste into `IMAGE_RESAMPLINGS`:\n\n{moved}"
    );
}

// ---- the full-text index (FT-22.5) -------------------------------------------

/// What `text_index_answers_are_stable_across_targets` hashes: the index's
/// dictionary and every answer of its query table, recorded from the first
/// target it runs on, which prints the line to paste, and held on every other.
const TEXT_INDEX_ANSWERS: &str = "03780e64ca9ecb6afbead34051ef821ce416df3400b5b94a3d9cbba85a3c8043";

/// The documents the index fingerprint reads, included by their bytes so the
/// `wasm32-wasip1` leg reads no file: five of the PDFs of `testdata/`, the two
/// encrypted ones opened with the user passwords `testdata/README.md` gives,
/// and the document search's built three pages ([`searched_document`]). All
/// draw Helvetica, whose metrics are the engine's own, so the default and
/// `bundled-fonts` builds read one text.
fn indexed_documents() -> Vec<Document> {
    let committed: [(&[u8], Option<&str>); 5] = [
        (include_bytes!("../../../testdata/simple-text.pdf"), None),
        (include_bytes!("../../../testdata/outline-3level.pdf"), None),
        (include_bytes!("../../../testdata/form-fields.pdf"), None),
        (
            include_bytes!("../../../testdata/encrypted-aes256.pdf"),
            Some("open-sesame"),
        ),
        (
            include_bytes!("../../../testdata/permissions-noprint.pdf"),
            Some("user"),
        ),
    ];
    let mut documents = Vec::new();
    for (bytes, password) in committed {
        let document = Document::open(bytes.to_vec()).expect("a committed fixture opens");
        if let Some(password) = password {
            document
                .authenticate(password)
                .expect("the README's user password");
        }
        documents.push(document);
    }
    documents.push(searched_document());
    documents
}

/// **A full-text index answers the same on every target** (FT-22.5,
/// `docs/design/text-index.md`): an index of [`indexed_documents`] asked a
/// table of terms, phrases — one across a page break, one through a word a
/// hyphen join mends across one — each boolean operator, proximity and
/// error-tolerant terms, composed, and its dictionary and every hit hashed:
/// each term and each document's word count, then each query's hits, every
/// hit's document and page and each word's position, page, text and quads,
/// every corner by its bits. The index hashes nothing and merges sorted
/// lists, and its boxes are text extraction's, so a last-place difference
/// between targets is another hash. Before it hashes, it holds each row to
/// find what it finds, a word boxed on two pages and every document
/// answered, so an index that stops finding fails rather than becomes the
/// pin.
#[test]
fn text_index_answers_are_stable_across_targets() {
    use tinker_pdf::{IndexOptions, Query, TextIndex};

    let documents = indexed_documents();
    let mut index = TextIndex::new(&IndexOptions::default());
    for document in &documents {
        index.add(document).expect("a readable document");
    }

    let term = |text: &str| Query::Term(text.to_string());
    let phrase =
        |texts: &[&str]| Query::Phrase(texts.iter().map(|text| text.to_string()).collect());
    let fuzzy = |text: &str, distance: u8| Query::Fuzzy {
        term: text.to_string(),
        distance,
    };
    let near = |left: Query, right: Query, within: u32| Query::Near {
        left: Box::new(left),
        right: Box::new(right),
        within,
    };
    let not = |include: Query, exclude: Query| Query::Not {
        include: Box::new(include),
        exclude: Box::new(exclude),
    };
    // Each row and whether it finds anything.
    let table: Vec<(Query, bool)> = vec![
        (term("fixture"), true),
        (term("THE"), true),
        (term("zebra"), false),
        (phrase(&["Tinker", "fixture"]), true),
        (phrase(&["3", "Tinker", "fixture"]), true),
        (phrase(&["the", "pagebreak", "where"]), true),
        (phrase(&["encrypted", "with", "AES"]), true),
        (phrase(&["printing", "is", "denied"]), true),
        (Query::And(vec![term("page"), term("fixture")]), true),
        (Query::And(vec![term("this"), term("document")]), true),
        (Query::And(vec![term("the"), term("cat")]), true),
        (
            Query::Or(vec![term("outline"), term("abab"), term("zebra")]),
            true,
        ),
        (not(term("fixture"), term("outline")), true),
        (not(term("the"), term("resume")), true),
        (near(term("quick"), term("fox"), 2), true),
        (near(term("tinker"), term("page"), 1), false),
        (near(phrase(&["the", "lazy"]), term("jumps"), 3), true),
        (fuzzy("resume", 2), true),
        (fuzzy("fixtrue", 2), true),
        (fuzzy("categry", 1), true),
        (Query::And(vec![fuzzy("resum", 1), term("and")]), true),
        (not(fuzzy("tinkr", 1), term("form")), true),
    ];

    let mut record = Vec::new();
    let text = |record: &mut Vec<u8>, text: &str| {
        record.extend_from_slice(&(text.len() as u64).to_be_bytes());
        record.extend_from_slice(text.as_bytes());
    };
    let terms = index.terms();
    record.extend_from_slice(&(terms.len() as u64).to_be_bytes());
    for term in &terms {
        text(&mut record, term);
    }
    for at in 0..index.documents() {
        let words = index
            .word_count(tinker_pdf::DocumentId(at))
            .expect("an indexed document");
        record.extend_from_slice(&words.to_be_bytes());
    }

    let mut answered = std::collections::BTreeSet::new();
    let mut across = 0usize;
    for (row, (query, finds)) in table.iter().enumerate() {
        let hits = index
            .query(query)
            .unwrap_or_else(|error| panic!("{query:?} refused: {error}"));
        assert_eq!(
            !hits.is_empty(),
            *finds,
            "row {row}, {query:?}: {} hits",
            hits.len()
        );
        record.extend_from_slice(&(row as u64).to_be_bytes());
        record.extend_from_slice(&(hits.len() as u64).to_be_bytes());
        for hit in &hits {
            answered.insert(hit.document.0);
            record.extend_from_slice(&hit.document.0.to_be_bytes());
            record.extend_from_slice(&hit.page.to_be_bytes());
            record.extend_from_slice(&(hit.words.len() as u64).to_be_bytes());
            for word in &hit.words {
                record.extend_from_slice(&word.position.to_be_bytes());
                record.extend_from_slice(&word.page.to_be_bytes());
                text(&mut record, &word.text);
                if word.quads.len() > 1 {
                    across += 1;
                }
                record.extend_from_slice(&(word.quads.len() as u64).to_be_bytes());
                for on in &word.quads {
                    record.extend_from_slice(&on.page.to_be_bytes());
                    record.extend_from_slice(&(on.quads.len() as u64).to_be_bytes());
                    for quad in &on.quads {
                        for (x, y) in [quad.ul, quad.ur, quad.ll, quad.lr] {
                            record.extend_from_slice(&x.to_bits().to_be_bytes());
                            record.extend_from_slice(&y.to_bits().to_be_bytes());
                        }
                    }
                }
            }
        }
    }
    assert!(across >= 1, "a word boxed on two pages: {across}");
    assert_eq!(
        answered.len(),
        documents.len(),
        "every document answers a row: {answered:?}"
    );
    let hash = sha(&record);
    assert_eq!(
        hash, TEXT_INDEX_ANSWERS,
        "the index's answers are not what they were. If two targets \
         disagree, this is a determinism bug; if the index changed on \
         purpose, read its answers first, then paste:\n\n\
         const TEXT_INDEX_ANSWERS: &str = \"{hash}\";\n"
    );
}

// ---- maps (AN-10b.7) ----------------------------------------------------------

/// What `places_on_maps_are_stable_across_targets` hashes: every answer of its
/// maps, recorded from the first target it runs on, which prints the line to
/// paste, and held on every other.
const MAP_PLACES: &str = "67015b1e43ce2e315fe6ef1edca1adc46325903e0ad92e8a6fe8326415d2c017";

/// **A point of a map shows the same place on every target** (AN-10b.7,
/// `docs/design/geospatial.md`): one map of each projection there is, on a
/// datum seven parameters from WGS 84, its corners stated in degrees, laid on
/// a box and asked at twenty points of it for the easting and northing, the
/// latitude and longitude and the place on WGS 84, and for where each of them
/// is shown, every number hashed by its bits. Each answer is held to go back
/// to its point before anything is hashed, so a map that stops answering fails
/// here rather than becoming the new pin.
#[test]
fn places_on_maps_are_stable_across_targets() {
    use tinker_pdf::geo::{CoordinateSystem, GeoMeasure, SystemKind};

    // Each projection with its parameters, and the south, west, north and east
    // of a map of it.
    const LAT: &str = "latitude_of_origin";
    const LON: &str = "central_meridian";
    const FIRST: &str = "standard_parallel_1";
    const SECOND: &str = "standard_parallel_2";
    const SCALE: &str = "scale_factor";
    type Map<'a> = (&'a str, &'a [(&'a str, f64)], [f64; 4]);
    let maps: &[Map<'_>] = &[
        (
            "Transverse_Mercator",
            &[(LAT, 0.0), (LON, 9.0), (SCALE, 0.9996)],
            [44.0, 6.0, 48.0, 12.0],
        ),
        (
            "Transverse_Mercator_South_Orientated",
            &[(LAT, 0.0), (LON, 29.0), (SCALE, 1.0)],
            [-30.0, 26.0, -24.0, 32.0],
        ),
        (
            "Mercator_1SP",
            &[(LON, 110.0), (SCALE, 0.997)],
            [-10.0, 95.0, 10.0, 120.0],
        ),
        (
            "Mercator_2SP",
            &[(LON, -45.0), (FIRST, 42.0)],
            [30.0, -60.0, 50.0, -30.0],
        ),
        (
            "Mercator_Auxiliary_Sphere",
            &[(LON, 0.0)],
            [-80.0, -175.0, 80.0, 175.0],
        ),
        (
            "Lambert_Conformal_Conic_1SP",
            &[(LAT, 18.0), (LON, -77.0), (SCALE, 1.0)],
            [17.5, -78.5, 18.6, -76.0],
        ),
        (
            "Lambert_Conformal_Conic_2SP",
            &[(LAT, 46.5), (LON, 3.0), (FIRST, 49.0), (SECOND, 44.0)],
            [41.0, -5.0, 51.0, 9.0],
        ),
        (
            "Albers_Conic_Equal_Area",
            &[(LAT, 23.0), (LON, -96.0), (FIRST, 29.5), (SECOND, 45.5)],
            [25.0, -120.0, 49.0, -70.0],
        ),
        (
            "Equidistant_Conic",
            &[(LAT, 23.0), (LON, -96.0), (FIRST, 29.5), (SECOND, 45.5)],
            [25.0, -120.0, 49.0, -70.0],
        ),
        (
            "Polar_Stereographic",
            &[(LAT, -71.0), (LON, 0.0)],
            [-85.0, 10.0, -65.0, 80.0],
        ),
        (
            "Stereographic",
            &[(LAT, 40.0), (LON, -100.0), (SCALE, 0.9999)],
            [30.0, -110.0, 50.0, -80.0],
        ),
        (
            "Double_Stereographic",
            &[(LAT, 52.156), (LON, 5.387), (SCALE, 0.999_907_9)],
            [50.7, 3.3, 53.6, 7.3],
        ),
        (
            "Lambert_Azimuthal_Equal_Area",
            &[(LAT, 52.0), (LON, 10.0)],
            [35.0, -10.0, 70.0, 35.0],
        ),
        (
            "Hotine_Oblique_Mercator_Azimuth_Center",
            &[
                ("latitude_of_center", 4.0),
                ("longitude_of_center", 115.0),
                ("azimuth", 53.3158),
                ("rectified_grid_angle", 53.1301),
                (SCALE, 0.999_84),
            ],
            [1.0, 109.0, 7.5, 119.0],
        ),
        (
            "Hotine_Oblique_Mercator_Two_Point_Natural_Origin",
            &[
                (LAT, 40.0),
                ("latitude_of_point_1", 47.5),
                ("longitude_of_point_1", -122.3),
                ("latitude_of_point_2", 25.7),
                ("longitude_of_point_2", -80.2),
            ],
            [26.0, -120.0, 48.0, -82.0],
        ),
        (
            "Polyconic",
            &[(LAT, 30.0), (LON, -96.0)],
            [25.0, -105.0, 45.0, -88.0],
        ),
        (
            "Cassini_Soldner",
            &[(LAT, 10.44), (LON, -61.33)],
            [10.0, -62.0, 11.4, -60.5],
        ),
        (
            "Cylindrical_Equal_Area",
            &[(FIRST, 30.0), (LON, -75.0)],
            [-30.0, -120.0, 30.0, -30.0],
        ),
        ("Sinusoidal", &[(LON, -90.0)], [-50.0, -85.0, 10.0, -35.0]),
    ];

    let mut record = Vec::new();
    for (name, parameters, [south, west, north, east]) in maps {
        let parameters: String = parameters
            .iter()
            .map(|(name, value)| format!("PARAMETER[\"{name}\",{value}],"))
            .collect();
        let text = format!(
            "PROJCS[\"map\",GEOGCS[\"g\",DATUM[\"d\",SPHEROID[\"s\",6378388,297],\
             TOWGS84[-87.5,-98.25,-121.125,0.5,-0.25,0.75,1.5]],PRIMEM[\"Greenwich\",0],\
             UNIT[\"degree\",0.0174532925199433]],PROJECTION[\"{name}\"],{parameters}\
             PARAMETER[\"false_easting\",500000],UNIT[\"foot\",0.3048006096012192]]"
        );
        let map = GeoMeasure::new(
            CoordinateSystem::from_text(SystemKind::Projected, &text),
            vec![[*south, *west], [*south, *east], [*north, *west]],
            vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]],
        );
        let laid = map.georeference([36.0, 72.0, 576.0, 720.0]);
        let laid = laid.unwrap_or_else(|error| panic!("{name}: {error}"));
        for at in 0..20u8 {
            let point = [
                36.0 + 135.0 * f64::from(at % 5),
                72.0 + 216.0 * f64::from(at / 5),
            ];
            let [x, y] = point;
            let answers = [
                laid.projected_at(x, y),
                laid.place_at(x, y),
                laid.wgs84_at(x, y),
            ]
            .map(|answer| answer.unwrap_or_else(|error| panic!("{name} at {point:?}: {error}")));
            let back = [
                laid.position_of_projected(answers[0]),
                laid.position_of(answers[1]),
                laid.position_of_wgs84(answers[2]),
            ]
            .map(|answer| answer.unwrap_or_else(|error| panic!("{name} at {point:?}: {error}")));
            for back in back {
                let off = (back[0] - x).abs() + (back[1] - y).abs();
                assert!(off < 1e-6, "{name}: {point:?} came back as {back:?}");
            }
            for number in answers.iter().chain(&back).flatten() {
                record.extend_from_slice(&number.to_bits().to_be_bytes());
            }
        }
    }
    let hash = sha(&record);
    assert_eq!(
        hash, MAP_PLACES,
        "the places on a map are not what they were. If two targets disagree, \
         this is a determinism bug; if the arithmetic changed on purpose, hold \
         it to its published examples first, then paste:\n\n\
         const MAP_PLACES: &str = \"{hash}\";\n"
    );
}

// ---- text set on pages (ED-45) --------------------------------------------------

/// What `a_filled_text_box_is_the_same_bytes_on_every_target` hashes: the
/// document, recorded from the first target it runs on, which prints the line
/// to paste, and held on every other.
#[cfg(feature = "cmap-predefined")]
const TEXT_BOX: &str = "9e549886db486e7e74991c985a3846ca3a4fd96dcc2ad480862a36fb3fa33101";

/// **A filled text box is the same bytes on every target** (ED-45.4): a page
/// with one box, justified, over three paragraphs — Latin divided at a soft
/// hyphen, Hebrew right to left, and Japanese — in an embedded face and, for
/// what it has no glyph for, a font named by its character collection, a last
/// line past the box's foot left out. Its bytes hold where every line breaks
/// and where each glyph stands on it. Before it hashes, it holds the page to
/// read as the lines the box says it set, a hyphen shown and the overflow
/// reported, so a box that stops filling fails rather than becoming the pin.
#[cfg(feature = "cmap-predefined")]
#[test]
fn a_filled_text_box_is_the_same_bytes_on_every_target() {
    use tinker_pdf::typeset::{SetText, TextFont, TextStyle};
    use tinker_pdf::{Alignment, CharacterCollection, CjkFont};

    let latin = include_bytes!("../../tinker-pdf-font/data/liberation/LiberationSans-Regular.ttf");
    let latin = TextFont::new(latin.to_vec()).expect("a face");
    let collection = CharacterCollection {
        registry: "Adobe".to_owned(),
        ordering: "Japan1".to_owned(),
        supplement: Some(4),
    };
    let japanese = CjkFont::new("Mincho", &collection).expect("a collection with a CMap");
    let japanese = TextFont::cjk(japanese);
    let style = TextStyle::new(&latin, 10.5).or(&japanese);
    let text = "A line ends at the last place it may, and each line that is \
                jus\u{AD}ti\u{AD}fied is as wide as its box, the slack shared \
                by its spaces.\n\
                \u{5E9}\u{5D5}\u{5E8}\u{5D4} \u{5DE}\u{5D9}\u{5DE}\u{5D9}\u{5DF} \
                \u{5DC}\u{5E9}\u{5DE}\u{5D0}\u{5DC} \u{5E2}\u{5DD} two words \
                \u{5D1}\u{5EA}\u{5D5}\u{5DB}\u{5D4}.\n\
                \u{65E5}\u{672C}\u{8A9E}\u{306E}\u{6587}\u{7AE0}\u{306F}\u{3001}\
                \u{5B57}\u{3068}\u{5B57}\u{306E}\u{9593}\u{3092}\u{7B49}\u{3057}\
                \u{304F}\u{958B}\u{3051}\u{308B}\u{3002}\nLeft out.";
    let mut builder = DocumentBuilder::new();
    let mut page = builder.begin_page(180.0, 160.0);
    let filled = builder
        .set_text_box(
            &mut page,
            &style,
            [20.0, 36.0, 160.0, 140.0],
            Alignment::Justify,
            text,
        )
        .expect("the box is drawn");
    builder.push_page(page);
    let bytes = built("the text box fingerprint's page", builder);

    assert_eq!(filled.overflow(), text.find("Left out."));
    let lines: Vec<&str> = filled
        .lines()
        .iter()
        .map(|line| line.line().text().trim_end())
        .collect();
    assert!(
        lines.iter().any(|line| line.ends_with('\u{AD}')),
        "{lines:?}"
    );
    let document = Document::open(bytes.clone()).expect("it opens");
    let read = document.page(0).expect("the page").text().plain_text();
    // A soft hyphen inside a line is drawn as nothing, and reads as itself.
    let read: Vec<&str> = read.lines().map(str::trim_end).collect();
    assert_eq!(read, lines);

    let hash = sha(&bytes);
    assert_eq!(
        hash, TEXT_BOX,
        "the text box is not the bytes it was. If two targets disagree, this \
         is a determinism bug; if how a box is filled or drawn changed on \
         purpose, read the page first, then paste:\n\n\
         const TEXT_BOX: &str = \"{hash}\";\n"
    );
}

// ---- a table of contents (ED-18) ------------------------------------------------

/// What `a_table_of_contents_is_the_same_on_every_target` hashes: the saved
/// document and the pixels of its pages of contents, recorded from the first
/// target it runs on, which prints the line to paste, and held on every other.
const TABLE_OF_CONTENTS: &str = "3100eb6d355fc2c195df0c383e4869acfeac683c62d48422197ed3d4f65c7591";

/// **A table of contents is the same bytes and the same pixels on every
/// target** (ED-18.2): the outline of a twenty-page document, two levels with
/// one title longer than its line, set in an embedded face on the pages before
/// the second one, saved, and the contents rendered. What it holds is where
/// each title breaks and each number stands, the dots between them, the links
/// and how many pages they all come to. Before it hashes, it holds the
/// contents to two pages with a link for each entry, and the number of the
/// last one to be its page's place, so contents that stop being made fail
/// rather than becoming the pin.
#[test]
fn a_table_of_contents_is_the_same_on_every_target() {
    use tinker_pdf::toc::TableOfContents;
    use tinker_pdf::typeset::{TextFont, TextStyle};
    use tinker_pdf::{DestKind, OutlineEntry, Target};

    let entry = |title: String, index: u32, children: Vec<OutlineEntry>| OutlineEntry {
        title,
        target: Some(Target::Page {
            index,
            view: DestKind::Fit,
        }),
        open: false,
        children,
        ..OutlineEntry::default()
    };
    let parts = (0..6u32).map(|part| {
        let sections = (1..4u32).map(|section| {
            let title = match section {
                2 => format!("Section {part}.2, whose title goes on past the end of its line"),
                _ => format!("Section {part}.{section}"),
            };
            entry(title, part * 3 + section, vec![])
        });
        entry(format!("Part {part}"), part * 3 + 1, sections.collect())
    });
    let mut builder = DocumentBuilder::new();
    for page in 0..20 {
        builder.add_page(220.0, 260.0, |drawn| {
            drawn.fill_rect(20.0, 20.0, 40.0 + f64::from(page), 40.0, 0.5);
        });
    }
    assert!(builder.set_outline(parts.collect()));
    let input = built("the contents fingerprint's document", builder);
    let document = Document::open(input.clone()).expect("it opens");

    let face = include_bytes!("../../tinker-pdf-font/data/liberation/LiberationSerif-Regular.ttf");
    let face = TextFont::new(face.to_vec()).expect("a face");
    let mut contents = TableOfContents::new(&TextStyle::new(&face, 9.0));
    contents.heading = Some(("Contents".to_owned(), TextStyle::new(&face, 14.0)));
    contents.margins = [24.0; 4];
    let mut editor = document.editor();
    let inserted = contents.insert(&mut editor, 1).expect("an outline");
    assert_eq!((inserted.pages.clone(), inserted.entries), (1..3, 24));
    let saved = editor.save(&tinker_pdf::WriteOptions::default());
    let made = written_support::rewritten("the contents fingerprint's file", &input, &saved);
    let mut hashed = saved;
    let mut links = 0;
    for index in inserted.pages {
        let page = made.page(index).expect("a page of the contents");
        links += page.links().len();
        let bitmap = page.render(&RenderOptions {
            scale: 2.0,
            ..RenderOptions::default()
        });
        assert!(ink(&bitmap) > 500, "page {index} draws its entries");
        hashed.extend_from_slice(&bitmap.width.to_be_bytes());
        hashed.extend_from_slice(&bitmap.height.to_be_bytes());
        hashed.extend_from_slice(&bitmap.data);
    }
    assert_eq!(links, 24);
    let read = made.page(2).expect("the second").text().plain_text();
    assert_eq!(read.lines().last(), Some("Section 5.3 21"));

    let hash = sha(&hashed);
    assert_eq!(
        hash, TABLE_OF_CONTENTS,
        "the contents are not what they were. If two targets disagree, this is \
         a determinism bug; if how contents are laid or drawn changed on \
         purpose, read the pages first, then paste:\n\n\
         const TABLE_OF_CONTENTS: &str = \"{hash}\";\n"
    );
}

// ---- a page with a header and a footer (ED-15) -----------------------------------

/// What `a_paginated_page_is_the_same_on_every_target` hashes: the saved
/// document and the pixels of its last page, recorded from the first target it
/// runs on, which prints the line to paste, and held on every other.
const PAGINATED_PAGE: &str = "7505de11f173559836791b6250cad61297cf7da5afa28443c1ed081589f3fc20";

/// **A page with a header and a footer is the same bytes and the same pixels
/// on every target** (ED-15.4): five texts of tokens in an embedded face, in
/// colour, put on the pages of a document whose last is shown turned and
/// cropped, saved, and that page rendered. What it holds is what each token
/// says, where the texts at the middle and at the right stand by their widths,
/// how a turned page is written upright, and the record of what was put there.
/// Before it hashes, it holds the page to say what the tokens stand for, and
/// the record to be found again, so a page that stops being paginated fails
/// rather than becoming the pin.
#[test]
fn a_paginated_page_is_the_same_on_every_target() {
    use tinker_pdf::pagination::{HeaderFooter, Tokens};
    use tinker_pdf::typeset::{TextFont, TextStyle};
    use tinker_pdf::{Date, InferenceOptions};

    let mut builder = DocumentBuilder::new();
    for page in 0..12 {
        builder.add_page(220.0, 160.0, |drawn| {
            drawn.fill_rect(60.0, 60.0, 40.0 + f64::from(page), 30.0, 0.5);
            if page == 11 {
                drawn.set_crop_box(10.0, 0.0, 220.0, 150.0);
            }
        });
    }
    let input = built("the pagination fingerprint's document", builder);
    let document = Document::open(input.clone()).expect("it opens");

    let face = include_bytes!("../../tinker-pdf-font/data/liberation/LiberationSans-Regular.ttf");
    let face = TextFont::new(face.to_vec()).expect("a face");
    let mut settings = HeaderFooter::new(Tokens::new(Date {
        year: 2026,
        month: 3,
        day: 9,
        hour: 7,
        minute: 5,
        second: 4,
        utc_offset_minutes: Some(0),
    }));
    settings.tokens.file = Some("r\u{E9}sum\u{E9}.pdf".to_owned());
    settings.header.left = "{file:stem}".to_owned();
    settings.header.right = "{date:DD.MM.YYYY}".to_owned();
    settings.footer.left = "{page:i}".to_owned();
    settings.footer.center = "{label}".to_owned();
    settings.footer.right = "{page:000}/{pages}".to_owned();
    settings.margins = [12.0, 9.0, 12.0, 9.0];
    settings.color = Some([0.7, 0.1, 0.2]);
    let mut editor = document.editor();
    assert!(editor.rotate_page(11, 90));
    let laid = settings
        .add(&mut editor, &TextStyle::new(&face, 8.0))
        .expect("it is drawn");
    assert_eq!(laid.pages, (0..12).collect::<Vec<u32>>());
    assert!(laid.without_room.is_empty() && laid.missing.is_empty());
    let saved = editor.save(&tinker_pdf::WriteOptions::default());
    let made = written_support::rewritten("the pagination fingerprint's file", &input, &saved);
    let recorded = HeaderFooter::recorded(&made.editor());
    assert_eq!(recorded.len(), 1);
    assert_eq!(recorded[0].settings, settings);

    let page = made.page(11).expect("the last page");
    // What is drawn there is no content of the page's: it is read with it.
    let all = InferenceOptions {
        hide_structure: true,
    };
    let lines = page.inferred_order(&all).blocks.into_iter();
    let lines = lines.flat_map(|block| block.lines);
    let mut said: Vec<String> = lines
        .flat_map(|line| {
            let words = line.text.split_whitespace().map(str::to_owned);
            words.collect::<Vec<_>>()
        })
        .collect();
    said.sort();
    assert_eq!(
        said,
        ["012/12", "09.03.2026", "12", "r\u{E9}sum\u{E9}", "xii"]
    );
    let bitmap = page.render(&RenderOptions {
        scale: 2.0,
        ..RenderOptions::default()
    });
    assert_eq!((bitmap.width, bitmap.height), (300, 420));
    assert!(ink(&bitmap) > 500, "the page draws its bar and its texts");
    let mut hashed = saved;
    hashed.extend_from_slice(&bitmap.width.to_be_bytes());
    hashed.extend_from_slice(&bitmap.height.to_be_bytes());
    hashed.extend_from_slice(&bitmap.data);

    let hash = sha(&hashed);
    assert_eq!(
        hash, PAGINATED_PAGE,
        "the header and the footer are not what they were. If two targets \
         disagree, this is a determinism bug; if how they are laid or drawn \
         changed on purpose, read the page first, then paste:\n\n\
         const PAGINATED_PAGE: &str = \"{hash}\";\n"
    );
}

// ---- a page with a Bates number (ED-14) -------------------------------------------

/// What `a_numbered_page_is_the_same_on_every_target` hashes: the saved
/// document and the pixels of its last page, recorded from the first target it
/// runs on, which prints the line to paste, and held on every other.
const NUMBERED_PAGE: &str = "7b14a294fc8d23b0c0f9be8aa6785a4325f78746baf849f136b3c0c140f96f8b";

/// **A page with a Bates number is the same bytes and the same pixels on every
/// target** (ED-14.2): two documents numbered one after the other in an
/// embedded face, between a prefix and a suffix and beside a text of the same
/// foot, the second a document of PDF 2.0, which is saved and its last page
/// rendered. What it holds is the number that page gets, where it stands by its
/// width, the artifact it is and the record of what was put there. Before it
/// hashes, it holds the page to bear the number the range says is the last.
#[test]
fn a_numbered_page_is_the_same_on_every_target() {
    use tinker_pdf::bates::BatesNumbering;
    use tinker_pdf::pagination::BatesCounter;
    use tinker_pdf::typeset::{TextFont, TextStyle};
    use tinker_pdf::{Date, InferenceOptions, WriteMode, WriteOptions};

    let face = include_bytes!("../../tinker-pdf-font/data/liberation/LiberationMono-Regular.ttf");
    let face = TextFont::new(face.to_vec()).expect("a face");
    let style = TextStyle::new(&face, 8.0);
    let counter = BatesCounter {
        prefix: "A\u{B7}".to_owned(),
        suffix: "/x".to_owned(),
        digits: 4,
        start: 9_998,
    };
    let day = Date {
        year: 2026,
        month: 3,
        day: 9,
        ..Date::default()
    };
    let mut numbering = BatesNumbering::new(counter, day);
    numbering.texts.footer.left = "{date}".to_owned();
    numbering.texts.margins = [15.0, 12.0, 15.0, 12.0];
    let mut hashed = Vec::new();
    for (version, pages) in [((1, 7), 1), ((2, 0), 3)] {
        let mut builder = DocumentBuilder::with_version(version.0, version.1);
        for page in 0..pages {
            builder.add_page(200.0, 120.0, |drawn| {
                drawn.fill_rect(20.0, 40.0, 30.0 + f64::from(page), 40.0, 0.4);
            });
        }
        let input = built("the numbering fingerprint's document", builder);
        let document = Document::open(input.clone()).expect("it opens");
        let mut editor = document.editor();
        let range = numbering.number(&mut editor, &style).expect("numbered");
        let saved = editor.save(&WriteOptions {
            mode: WriteMode::Rewrite,
            version,
            ..WriteOptions::default()
        });
        let made = written_support::rewritten("the numbering fingerprint's file", &input, &saved);

        let page = made.page(pages - 1).expect("the last page");
        let all = InferenceOptions {
            hide_structure: true,
        };
        let lines = page.inferred_order(&all).blocks.into_iter();
        let lines = lines.flat_map(|block| block.lines);
        let said: Vec<String> = lines.map(|line| line.text).collect();
        let said = said.join(" ");
        assert!(
            said.contains("2026-03-09") && said.ends_with(&range.last),
            "{said}: {range:?}"
        );
        let bitmap = page.render(&RenderOptions {
            scale: 2.0,
            ..RenderOptions::default()
        });
        assert!(ink(&bitmap) > 500, "the page draws its bar and its number");
        hashed.extend_from_slice(&saved);
        hashed.extend_from_slice(&bitmap.width.to_be_bytes());
        hashed.extend_from_slice(&bitmap.height.to_be_bytes());
        hashed.extend_from_slice(&bitmap.data);
    }
    assert_eq!(numbering.counter.start, 10_002);

    let hash = sha(&hashed);
    assert_eq!(
        hash, NUMBERED_PAGE,
        "the Bates numbers are not what they were. If two targets disagree, \
         this is a determinism bug; if how they are written, laid or drawn \
         changed on purpose, read the pages first, then paste:\n\n\
         const NUMBERED_PAGE: &str = \"{hash}\";\n"
    );
}

// ---- a page with watermarks (ED-16) -----------------------------------------------

/// What `a_watermarked_page_is_the_same_on_every_target` hashes: the saved
/// document and the pixels of its page for each occasion, recorded from the
/// first target it runs on, which prints the line to paste, and held on every
/// other.
const WATERMARKED_PAGE: &str = "b621b67f2d9dc1e191317aa47d329efdd6b0d92a82c1ef66eb1cd8f305298ab0";

/// **A watermarked page is the same bytes and the same pixels on every target**
/// (ED-16.2): on a cropped page that is shown turned, a picture under all it
/// draws, as large as covers it at an angle; a text of two lines in an embedded
/// face, turned by no quarter, seen through and for paper alone; and an SVG as
/// an annotation for a screen alone. The document is saved and the page
/// rendered for paper and for a screen. What it holds is where each stands, by
/// the turn's own sine and cosine and by what the letters cover, and the record
/// of each. Before it hashes, it holds the two renders to be other pictures and
/// the records to be read back.
#[cfg(feature = "svg")]
#[test]
fn a_watermarked_page_is_the_same_on_every_target() {
    use tinker_pdf::typeset::{TextFont, TextStyle};
    use tinker_pdf::watermark::{Carrier, Occasion, Scale, Watermark, WatermarkSource};
    use tinker_pdf::{Artwork, Date, ImageData, Usage};

    let mut builder = DocumentBuilder::new();
    let mut page = builder.begin_page(240.0, 160.0);
    page.fill_rect(60.0, 50.0, 80.0, 30.0, 0.4);
    page.set_crop_box(20.0, 10.0, 220.0, 150.0);
    builder.push_page(page);
    let input = built("the watermark fingerprint's document", builder);
    let document = Document::open(input.clone()).expect("it opens");
    let mut editor = document.editor();
    assert!(editor.rotate_page(0, 90));

    let day = Date {
        year: 2026,
        month: 3,
        day: 9,
        ..Date::default()
    };
    let shades: Vec<u8> = (0..48u8).map(|shade| 140 + shade * 2).collect();
    let picture = ImageData::Rgb8 {
        width: 4,
        height: 4,
        data: &shades,
    };
    let mut background = Watermark::background(day);
    background.rotation = 12.5;
    let laid = background.add(&mut editor, WatermarkSource::Image(&picture));
    assert_eq!(laid.expect("a background").pages, [0]);

    let face = include_bytes!("../../tinker-pdf-font/data/liberation/LiberationSerif-Italic.ttf");
    let face = TextFont::new(face.to_vec()).expect("a face");
    let mut text = Watermark::new(day);
    text.scale = Scale::Within(0.75);
    text.rotation = 33.0;
    text.opacity = 0.4;
    text.occasion = Occasion::Printed;
    let draft = WatermarkSource::Text {
        text: "\u{C9}bauche\nf\u{FC}r j",
        style: &TextStyle::new(&face, 20.0),
        color: Some([0.8, 0.1, 0.2]),
    };
    text.add(&mut editor, draft).expect("a text");

    let seal = br#"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="30">
        <path d="M4 26 L20 4 L36 26 Z" fill="teal" stroke="black" stroke-width="2"/></svg>"#;
    let seal = Artwork::svg(seal).expect("an SVG");
    let mut corner = Watermark::new(day);
    corner.carrier = Carrier::Annotation;
    corner.occasion = Occasion::Viewed;
    corner.at = [1.0, 0.0];
    corner.offset = [-6.0, 6.0];
    corner
        .add(&mut editor, WatermarkSource::Artwork(&seal))
        .expect("a seal");

    let saved = editor.save(&tinker_pdf::WriteOptions::default());
    let made = written_support::rewritten("the watermark fingerprint's file", &input, &saved);
    let recorded = Watermark::recorded(&made.editor());
    let settings: Vec<_> = recorded.iter().map(|had| had.settings.clone()).collect();
    for laid in [&background, &text, &corner] {
        assert!(settings.contains(laid), "{laid:?} of {settings:?}");
    }
    let page = made.page(0).expect("the page");
    let mut hashed = saved;
    let mut pictures = Vec::new();
    for usage in [Usage::Print, Usage::View] {
        let bitmap = page.render(&RenderOptions {
            scale: 2.0,
            usage: Some(usage),
            ..RenderOptions::default()
        });
        assert_eq!((bitmap.width, bitmap.height), (280, 400));
        hashed.extend_from_slice(&bitmap.width.to_be_bytes());
        hashed.extend_from_slice(&bitmap.height.to_be_bytes());
        hashed.extend_from_slice(&bitmap.data);
        pictures.push(bitmap.data);
    }
    assert_ne!(pictures[0], pictures[1], "paper and a screen differ");

    let hash = sha(&hashed);
    assert_eq!(
        hash, WATERMARKED_PAGE,
        "the watermarks are not what they were. If two targets disagree, this \
         is a determinism bug; if how they are placed, written or drawn changed \
         on purpose, read the page first, then paste:\n\n\
         const WATERMARKED_PAGE: &str = \"{hash}\";\n"
    );
}

// ---- a page of 3D annotations (AN-11b.6) ------------------------------------------

/// What `a_page_of_artworks_is_the_same_on_every_target` hashes: the page's pixels
/// each way it is drawn, recorded from the first target it runs on, which prints
/// the line to paste, and held on every other.
const PAGE_OF_ARTWORKS: &str = "ff25b06c5a9ba5ef49b51dada7d20b34f4dff01d2976dffc0c08e4b14b3c2096";

/// **A page of 3D annotations is the same pixels on every target** (AN-11b.6): the
/// `render_page` seed of 13.6, whose views have between them everything a view can
/// say, `three_d_pages.rs`'s `everything`, which holds each to be seen. It is drawn
/// as by default and with the artwork of every annotation, at one pixel to a point
/// and at one and a half, at eight bits a colour and at sixteen. What it holds is
/// the arithmetic between a view and a pixel: a projection's tangent, a section's
/// turns, a scheme's lights, a texture's samples, and the edges of a face. Before
/// it hashes, it holds every artwork whose format is read to be drawn.
#[test]
fn a_page_of_artworks_is_the_same_on_every_target() {
    use tinker_pdf::three_d::ArtworkRendering;
    use tinker_pdf::PixelFormat;

    let seed = include_bytes!("../../../fuzz/corpus/render_page/artworks.pdf");
    let document = Document::open(seed.to_vec()).expect("it opens");
    let page = document.page(0).expect("a page");
    let mut hashed = Vec::new();
    for artwork in [ArtworkRendering::Activated, ArtworkRendering::Always] {
        for (scale, format) in [(1.0, PixelFormat::Rgb8), (1.5, PixelFormat::Rgb8.wide())] {
            let options = RenderOptions {
                artwork,
                scale,
                format,
                ..RenderOptions::default()
            };
            let bitmap = page.render(&options);
            let prc = RenderWarning::UndrawnArtwork {
                annotation: 3,
                reason: "Prc".to_string(),
            };
            assert_eq!(bitmap.warnings, [prc]);
            let without = page.render(&RenderOptions {
                artwork: ArtworkRendering::Never,
                ..options
            });
            assert!(bitmap.data != without.data, "the artworks are drawn");
            hashed.extend_from_slice(&bitmap.width.to_be_bytes());
            hashed.extend_from_slice(&bitmap.height.to_be_bytes());
            hashed.extend(bitmap.data);
        }
    }

    let hash = sha(&hashed);
    assert_eq!(
        hash, PAGE_OF_ARTWORKS,
        "the artworks of a page are not what they were. If two targets disagree, \
         this is a determinism bug; if how they are drawn changed on purpose, look \
         at the page first, then paste:\n\n\
         const PAGE_OF_ARTWORKS: &str = \"{hash}\";\n"
    );
}

// ---- merged documents (ED-13.8) --------------------------------------------------

/// What `merged_documents_are_the_same_bytes_on_every_target` hashes, for each
/// way its documents are put into one: the saved file; and, alike for both, the
/// picture of every page. Recorded from the first target it runs on, which
/// prints what to paste, and held on every other.
const MERGED_DOCUMENTS: [(&str, &str); 2] = [
    (
        "numbered, their outlines as one",
        "8e7428a292d885c9ab3872031c56d4ef3da319f4482d275ea4a6c396d305a09b",
    ),
    (
        "named, an outline each",
        "bf024f6fffeea3bcf35e70267259acb518de5c942a8fcee580a7f0b4e946743e",
    ),
];
const MERGED_PAGES: &str = "2ecf3e7a2a1cb2cfa2a194c1d25a9d7ff32e411ce9225653df11ebd070f9b7f4";

/// A document of two pages, each `width` points wide, for a merge with others
/// made here: it has one of each kind of thing a merge joins, called what theirs
/// is called. Its elements are of a type that it maps to `standard`, and its layer
/// is shown where `shown` says so. It draws shapes, and text in the face it
/// embeds, so a default build and a `bundled-fonts` one draw one picture.
fn to_merge(width: u32, standard: &[u8], shown: bool) -> Vec<u8> {
    use tinker_pdf::{
        DestKind, Dict, EmbeddedFile, LabelStyle, NewField, NewFieldKind, Object, OutlineEntry,
        PageLabelRange, PdfString, Rect, Tag, Target, WriteOptions,
    };

    let mut builder = DocumentBuilder::new();
    assert!(builder.add_embedded_font(b"F0", b"Curvy", &curvy_font()));
    assert!(builder.map_role(b"Line", standard));
    builder.set_language("en");
    let layer = builder.add_layer("Plans", shown).expect("a layer");
    // Each page leads to the other, the first by a name and the second by itself.
    let notes = || Target::Named(b"notes".to_vec());
    let first = || Target::Page {
        index: 0,
        view: DestKind::Fit,
    };
    for (page, target) in [notes(), first()].iter().enumerate() {
        let along = 12.5 * (page + 1) as f64;
        builder.add_page(f64::from(width), 100.0, |drawn| {
            let tag = Tag::new(b"Line").id(format!("line {page}").as_bytes());
            drawn.tagged_with(&tag, |drawn| {
                drawn.text(b"F0", 13.0, along, 70.0, &format!("Page {page} of {width}"));
            });
            assert!(drawn.optional(layer, |drawn| drawn.fill_rect(along, 40.0, 60.0, 20.5, 0.4)));
            assert!(drawn.link(100.0, 5.0, 150.0, 30.0, target));
        });
    }
    assert!(builder.add_named_destination(b"notes", 1, DestKind::Fit));
    assert!(builder.set_outline(vec![OutlineEntry {
        title: format!("Notes of {width}"),
        target: Some(notes()),
        open: false,
        children: Vec::new(),
        ..OutlineEntry::default()
    }]));
    let input = built("a document to merge", builder);

    let mut editor = Document::open(input.clone()).expect("it opens").editor();
    let labels = PageLabelRange {
        first_page: 0,
        style: LabelStyle::RomanLower,
        prefix: Some(format!("{width}-")),
        start: 3,
    };
    editor.set_page_labels(&[labels]).expect("they are set");
    let field = NewFieldKind::Checkbox {
        page: 1,
        rect: Rect {
            x0: 20.0,
            y0: 10.0,
            x1: 36.0,
            y1: 26.0,
        },
        export: "Yes".to_string(),
        checked: true,
    };
    let field = editor.add_field(&NewField::new("agree", field));
    field.expect("the field is made");
    let file = EmbeddedFile {
        name: "notes.txt".to_string(),
        filename: "notes.txt".to_string(),
        data: format!("of {width}").into_bytes(),
        ..EmbeddedFile::default()
    };
    editor.attach_file(&file).expect("it is attached");
    let text = |text: String| Object::String(PdfString::literal(text.into_bytes()));
    let mut script = Dict::new();
    let kind = Object::Name(editor.intern(b"JavaScript"));
    script.insert(editor.intern(b"S"), kind);
    script.insert(editor.intern(b"JS"), text(format!("var width = {width};")));
    let filed = vec![text("open".to_string()), Object::Dict(script)];
    let mut scripts = Dict::new();
    scripts.insert(editor.intern(b"Names"), Object::Array(filed));
    let scripts = editor.set_entry("/Root/Names/JavaScript", Object::Dict(scripts));
    scripts.expect("they are filed");
    let bytes = editor.save(&WriteOptions::default());
    written_support::rewritten("a document to merge, with a form", &input, &bytes);
    bytes
}

/// **Merged documents are the same bytes and draw the same pictures on every
/// target** (ED-13.8, `docs/design/merge.md`): two documents put into a third,
/// one after its pages and one between them, that have one of each kind of thing a
/// merge joins under one name — a destination that a link and an outline item say,
/// an embedded file, a script, a field, a type and an identifier of the structure,
/// a layer and page labels — under both renamings and both outline modes, the
/// files hashed, and the pictures of their pages.
///
/// Before it hashes, it holds each name to be renamed in each source and nothing
/// to be warned of, each page to draw what it draws in its own document, each
/// link to lead to the other page of its own, and what each has beside its pages
/// to be read from the whole, so a merge that loses one of them fails rather than
/// becomes the pin.
#[test]
fn merged_documents_are_the_same_bytes_on_every_target() {
    use tinker_pdf::{
        Action, Destination, Merge, MergeOptions, NameKind, OutlineMode, Renaming, WriteOptions,
    };

    let [first, second, third] = [
        to_merge(180, b"P", true),
        to_merge(200, b"H1", false),
        to_merge(220, b"H2", true),
    ];
    let open = |bytes: &Vec<u8>| Document::open(bytes.clone()).expect("it opens");
    let sources = [open(&first), open(&second), open(&third)];
    // Which page of which document each is.
    let pages = [(0, 0), (2, 0), (2, 1), (0, 1), (1, 0), (1, 1)];
    let each = OutlineMode::PerDocument {
        first: "first".to_string(),
    };
    let ways = [
        (
            Renaming::Numbered,
            OutlineMode::Joined,
            ["notes_2", "notes_3"],
        ),
        (Renaming::Named, each, ["second_notes", "third_notes"]),
    ];
    let mut moved = String::new();
    let mut pictures = Vec::new();
    for ((renaming, outline, notes), (name, pinned)) in ways.into_iter().zip(MERGED_DOCUMENTS) {
        let mut editor = sources[0].editor();
        let mut merge = Merge::new(&mut editor, MergeOptions { renaming, outline });
        assert_eq!(merge.append(&sources[1], "second"), Ok(2..4), "{name}");
        assert_eq!(merge.insert(&sources[2], "third", 1), Ok(1..3), "{name}");
        let merged = merge.finish();
        assert_eq!(merged.warnings, [], "{name}");
        for (document, notes) in [1, 2].into_iter().zip(notes) {
            let renamed = merged
                .renamed
                .iter()
                .filter(|name| name.document == document);
            let kinds: Vec<&NameKind> = renamed.clone().map(|name| &name.kind).collect();
            for kind in [
                NameKind::Destination,
                NameKind::EmbeddedFile,
                NameKind::Script,
                NameKind::Field,
                NameKind::StructureType,
                NameKind::ElementId,
            ] {
                assert!(
                    kinds.contains(&&kind),
                    "{name}: no {kind} of {document}: {kinds:?}"
                );
            }
            let mut called = renamed.map(|name| name.new_text());
            assert!(called.any(|called| called == notes), "{name}: no {notes}");
        }

        let saved = editor.save(&WriteOptions {
            deduplicate_streams: true,
            ..WriteOptions::default()
        });
        written_support::rewritten("merged documents", &first, &saved);
        let document = open(&saved);
        assert_eq!(document.page_count(), 6, "{name}");
        let mut drawn = Vec::new();
        for (at, (source, page)) in (0..).zip(pages) {
            let own = sources[source].page(page).expect("its page");
            let here = document.page(at).expect("the page");
            let picture = here.render(&RenderOptions::default());
            let floor = 60;
            assert!(
                ink(&picture) > floor,
                "{name}: page {at} is as good as blank"
            );
            let own = own.render(&RenderOptions::default());
            assert!(
                picture.data == own.data,
                "{name}: page {at} is another picture"
            );
            drawn.extend_from_slice(&picture.width.to_be_bytes());
            drawn.extend_from_slice(&picture.height.to_be_bytes());
            drawn.extend_from_slice(&picture.data);

            let led = pages
                .iter()
                .position(|(of, other)| *of == source && *other != page);
            let led = led.map(|page| page as u32);
            let links = here.links();
            let [link] = &links[..] else {
                panic!("{name}: page {at} has {} links", links.len());
            };
            let target = match &link.target {
                Some(Action::GoTo(Destination::Named(name))) => {
                    tinker_pdf_cos::dest::Resolver::new(document.cos()).resolve_named(name)
                }
                Some(Action::GoTo(target)) => Some(target.clone()),
                other => panic!("{name}: page {at} leads to {other:?}"),
            };
            match target {
                Some(Destination::Explicit { page_index, .. }) => {
                    assert_eq!(page_index, led, "{name}: page {at}");
                }
                other => panic!("{name}: page {at} leads to {other:?}"),
            }
        }
        pictures.push(sha(&drawn));

        let labels = [
            "180-iii", "220-iii", "220-iv", "180-iv", "200-iii", "200-iv",
        ];
        assert_eq!(document.page_labels(), labels, "{name}");
        let layers: Vec<bool> = document
            .layers()
            .iter()
            .map(|layer| layer.visible)
            .collect();
        assert_eq!(layers, [true, false, true], "{name}");
        let beside = [
            document.form_fields().len(),
            document.attachments().len(),
            document.document_scripts().len(),
            document.outline().len(),
        ];
        assert_eq!(
            beside, [3; 4],
            "{name}: fields, files, scripts and outlines"
        );

        let hash = sha(&saved);
        if hash != pinned {
            moved.push_str(&format!("    (\"{name}\", \"{hash}\"),\n"));
        }
    }
    assert!(
        pictures[0] == pictures[1],
        "the names a merge gives draw nothing"
    );
    if pictures[0] != MERGED_PAGES {
        moved.push_str(&format!(
            "const MERGED_PAGES: &str = \"{}\";\n",
            pictures[0]
        ));
    }
    assert!(
        moved.is_empty(),
        "the merged documents are not the bytes they were, or do not draw what they \
         did. If two targets disagree, this is a determinism bug; if what a merge \
         writes changed on purpose, read the document first, then paste:\n\n{moved}"
    );
}

// ---- pages of other formats put into a PDF (ED-42.2) -----------------------------

/// What `pages_of_every_format_put_into_a_pdf_are_the_same_bytes_on_every_target`
/// hashes: the saved file. Recorded from the first target it runs on, which prints
/// what to paste, and held on every other.
const INSERTED_FORMATS: &str = "a49094ff817bd89aa0029fa96175f64d41015ebc048a48a0a6dc271d3a263877";

/// **A PDF with pages of every other format among its own is the same bytes on
/// every target** (ED-42.2, `docs/design/merge.md`): the documents of
/// `testdata/formats/`, a book, a comic, a drawing, Markdown, an HTML page, an XPS
/// document, a picture and an FB2 book, each on the page it is laid out on where
/// nobody asks for another, put one after another between the two pages of a PDF
/// that has one of each kind of thing a merge joins, and the file hashed.
///
/// Before it hashes, it holds each page put in to draw and to say what it does in
/// the document it was opened as, and each link between two pages of one to lead
/// between them here, so a conversion that loses one of them fails rather than
/// becomes the pin. The text is compared in a face given to both, since a default
/// build has none for a file that embeds none; the hash is of the file alone, which
/// no build's faces are in.
#[cfg(feature = "full")]
#[test]
fn pages_of_every_format_put_into_a_pdf_are_the_same_bytes_on_every_target() {
    use tinker_pdf::{Action, Destination, Merge, MergeOptions, OpenOptions, WriteOptions};

    macro_rules! formats {
        ($($name:literal),+) => {
            [$(($name, &include_bytes!(concat!("../../../testdata/formats/", $name))[..])),+]
        };
    }
    let formats = formats![
        "book.epub",
        "comic.cbz",
        "drawing.svg",
        "notes.md",
        "page.html",
        "pages.xps",
        "picture.png",
        "story.fb2"
    ];
    let faces = |document: Document| {
        document.with_fonts(std::sync::Arc::new(SimpleFontProvider::new(curvy_font())))
    };
    let own = to_merge(180, b"P", true);
    let mut editor = Document::open(own.clone()).expect("it opens").editor();
    let mut merge = Merge::new(&mut editor, MergeOptions::default());
    let mut put = Vec::new();
    let mut at = 1;
    for (name, bytes) in formats {
        let options = OpenOptions::default();
        let opened = match name.ends_with(".md") {
            true => Document::open_markdown(bytes, &options),
            false => Document::open_with(bytes, &options),
        };
        let document = converted(name, opened.expect(name));
        let pages = merge.insert(&document, name, at).expect(name);
        assert_eq!(pages.len(), document.page_count() as usize, "{name}");
        at = pages.end;
        put.push((name, faces(document), pages.start));
    }
    merge.finish();
    let saved = editor.save(&WriteOptions {
        deduplicate_streams: true,
        ..WriteOptions::default()
    });
    written_support::rewritten("pages of every format in a PDF", &own, &saved);

    let whole = faces(Document::open(saved.clone()).expect("it opens"));
    let mut within = 0;
    for (name, document, start) in &put {
        for page in 0..document.page_count() {
            let was = document.page(page).expect("its page");
            let here = whole.page(start + page).expect("the page");
            let [before, after] = [&was, &here].map(|p| p.render(&RenderOptions::default()));
            assert!(ink(&after) > 200, "{name}: page {page} is as good as blank");
            assert!(
                before.data == after.data,
                "{name}: page {page} is another picture"
            );
            let [before, after] = [&was, &here].map(|p| p.text().plain_text());
            assert_eq!(before, after, "{name}: page {page}");
            let leads = |page: &tinker_pdf::Page| -> Vec<Option<u32>> {
                let links = page.links();
                let to = links.iter().map(|link| match &link.target {
                    Some(Action::GoTo(Destination::Explicit { page_index, .. })) => *page_index,
                    _ => None,
                });
                to.collect()
            };
            let moved = leads(&was).into_iter().map(|to| to.map(|to| to + start));
            let moved: Vec<Option<u32>> = moved.collect();
            assert_eq!(leads(&here), moved, "{name}: page {page}");
            within += moved.iter().flatten().count();
        }
    }
    assert_eq!(within, 6, "the links between two places of one document");
    assert_eq!(whole.page_count(), at + 1);

    let hash = sha(&saved);
    assert!(
        hash == INSERTED_FORMATS,
        "the PDF with pages of other formats is not the bytes it was. If two targets \
         disagree, this is a determinism bug; if what a conversion or a merge writes \
         changed on purpose, read the document first, then paste:\n\n\
         const INSERTED_FORMATS: &str = \"{hash}\";\n"
    );
}

// ---- the filter over a page's content (ED-04) ----------------------------------

/// The streams the page at `at` draws, each with its content.
fn page_content(editor: &tinker_pdf::DocumentEditor, at: u32) -> Vec<(u32, Vec<u8>)> {
    let page = editor.page_ref(at).expect("the page");
    let parts = editor.page_contents(page).into_iter();
    let decoded = parts.map(|part| (part.num, editor.stream_bytes(part)));
    decoded
        .map(|(num, bytes)| (num, bytes.expect("it decodes")))
        .collect()
}

/// **A filter that changes nothing leaves every fixture's content as it is**
/// (ED-04.1): byte for byte, whether the content is interpreted for it or only
/// read, whether it says nothing of an operator or says to keep it, and with
/// every operator handed over once, whose bytes joined are the content.
#[test]
fn a_filter_that_changes_nothing_leaves_every_fixture_s_content() {
    use tinker_pdf::content_filter::{ContentEdits, ContentFilter, ContentOperation, Pass};

    struct Unchanged {
        reads_state: bool,
        keeps: bool,
        read: Vec<u8>,
    }

    impl ContentFilter for Unchanged {
        fn reads_state(&self) -> bool {
            self.reads_state
        }

        fn operation(&mut self, operation: &ContentOperation<'_>, edits: &mut ContentEdits<'_>) {
            assert_eq!(operation.state().is_some(), self.reads_state);
            self.read.extend_from_slice(operation.written());
            if self.keeps {
                edits.keep();
            }
        }
    }

    for fixture in GOLDEN {
        let (document, at) = opened(fixture);
        let name = fixture.name;
        let mut editor = document.editor();
        let before = page_content(&editor, at);
        assert!(!before.is_empty(), "the {name} fixture draws nothing");
        let mut joined = Vec::new();
        for (_, part) in &before {
            joined.extend_from_slice(part);
            joined.push(b'\n');
        }
        for (reads_state, keeps) in [(true, true), (true, false), (false, true), (false, false)] {
            let mut filter = Unchanged {
                reads_state,
                keeps,
                read: Vec::new(),
            };
            let applied = Pass::new(&mut editor).page(at, &mut filter);
            assert!(applied.expect(name).written.is_empty(), "{name}");
            assert!(filter.read == joined, "{name} is not read whole");
        }
        assert!(!editor.is_dirty(), "{name}");
        assert!(page_content(&editor, at) == before, "{name}");
    }
}

/// `saved`, a fixture's document after an edit, opened with the host's faces the
/// fixture is opened with. A book is a PDF by then, and its page box with it.
fn opened_again(fixture: &Fixture, saved: Vec<u8>) -> Document {
    let options = match fixture.open {
        Open::Closed => OpenOptions::default(),
        Open::Book { .. } => OpenOptions::default().with_fonts(book_face()),
        #[cfg(all(feature = "epub", feature = "hyphenation"))]
        Open::Hyphenated { .. } => OpenOptions::default().with_fonts(book_face()),
        #[cfg(feature = "cmap-predefined")]
        Open::Substituted => OpenOptions::default().with_fonts(substitute_face()),
        Open::Symbolic => OpenOptions::default().with_fonts(symbolic_face()),
        Open::Matched => OpenOptions::default()
            .with_fonts(matched_face())
            .with_metric_matching(true),
    };
    Document::open_with(saved, &options).expect("what was saved opens")
}

/// The render of a fixture's page, and its text.
fn drawn(fixture: &Fixture, document: &Document, at: u32) -> (Bitmap, String) {
    let page = document.page(at).expect("a page");
    let bitmap = page.render(&(fixture.options)());
    checked(fixture, &bitmap);
    (bitmap, page.text().plain_text())
}

/// Holds every fixture's page, cleaned as `options` say, to the bytes it draws
/// and the text it reads as, and to coming out as it is when it is cleaned
/// again. How many fixtures were written otherwise than they are.
fn cleaned_alike(options: &tinker_pdf::clean::CleanOptions) -> usize {
    use tinker_pdf::clean::{self, CleanReport};

    let mut rewritten = 0;
    for fixture in GOLDEN {
        let (document, at) = opened(fixture);
        let name = fixture.name;
        let (bitmap, text) = drawn(fixture, &document, at);
        let mut editor = document.editor();
        let report = clean::page(&mut editor, at, options).expect("the page is there");
        assert!(report.left.is_empty(), "{name}");
        rewritten += usize::from(!report.written.is_empty());
        let again = clean::page(&mut editor, at, options);
        assert_eq!(again, Some(CleanReport::default()), "{name}");
        let input = document.cos().bytes().to_vec();
        let saved = editor.save(&tinker_pdf::WriteOptions::default());
        written_support::rewritten(name, &input, saved.clone());
        let cleaned = opened_again(fixture, saved);
        let (is, reads) = drawn(fixture, &cleaned, at);
        render_support::same_picture(bitmap, is, name);
        assert_eq!(reads, text, "{name}");
    }
    rewritten
}

/// **A normalised page renders identically** (ED-04.2): every fixture's page with
/// its content, and that of every stream it names, written an operator a line in
/// the shortest numbers draws the same bytes and reads as the same text, and
/// normalising it again changes nothing.
#[test]
fn a_normalised_page_renders_identically() {
    let plain = tinker_pdf::clean::CleanOptions {
        normalise: true,
        ..tinker_pdf::clean::CleanOptions::NONE
    };
    let rewritten = cleaned_alike(&plain);
    assert!(
        rewritten > GOLDEN.len() / 2,
        "only {rewritten} were not plain"
    );
}

/// And so does a page with everything done to it that a cleaning does (ED-04).
#[test]
fn a_cleaned_page_renders_identically() {
    cleaned_alike(&tinker_pdf::clean::CleanOptions::default());
}

/// What `a_cleaned_page_is_the_same_bytes_on_every_target` hashes: the saved
/// file, recorded from the first target it runs on, which prints the line to
/// paste, and held on every other.
const CLEANED_DOCUMENT: &str = "73502e46be14c5bb1c0c85ce7825132af0ce1dfbf1bdf0c2ca7522e51c5c3a7d";

/// **A cleaned page is the same bytes on every target** (ED-04.6): one page and
/// the form it draws, by the SHA-256 of the file they are saved in. Numbers are
/// written in their shortest form from what was read of them, exponents, signs
/// and all; strings and names in every escape; an inline image as it stands. The
/// page leaves a save, a colour, a text object and two sequences behind it, and
/// sets colours it paints nothing in. Before it hashes, it holds the page to
/// what it comes to, so one that is cleaned less fails rather than becoming the
/// pin.
#[test]
fn a_cleaned_page_is_the_same_bytes_on_every_target() {
    use tinker_pdf::clean::{self, CleanOptions, CleanReport};
    use tinker_pdf::{DocumentBuilder, FormXObject, WriteOptions};

    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F0", b"Helvetica");
    builder.add_form(
        b"Fm",
        &FormXObject {
            bbox: [0.0, 0.0, 50.0, 50.0],
            matrix: None,
            group: None,
            content: b"Q 0 g .10 .20 .30 rg 0.0 0 50 5e1 re f q",
        },
    );
    builder.add_page(200.0, 200.0, |page| {
        page.raw(
            b"Q 0 g 1 g 1.250 0 0 +1.25 -.0 0.3333333333333333 cm % drawn larger\n\
              0.1 0.2 0.30000000000000004 rg/#46m Do 0 0 1 RG 1 0 0 RG \
              1234567.5 -0.000001 m 100000000000 2.5e-3 l S \
              q 9 0 0 9 60 60 cm BI/W 2/H 1/BPC 8/CS/G ID \x07\xf0 EI Q \
              /Span<</ActualText(\\101\\)\\n)/E<414243>/MCID 0>>BDC \
              q BT/F0 12.0 Tf 9 100.10 Td[(a\\(b\\)c\\\n)-120.00<4142>]TJ /Note BMC (\\7) Tj",
        );
    });
    let input = builder.finish();
    let document = Document::open(input.clone()).expect("it opens");
    let mut editor = document.editor();
    let report = clean::apply(&mut editor, &CleanOptions::default());
    let content = page_content(&editor, 0).remove(0).1;
    let expected = b"q\n1.25 0 0 1.25 -0 0.3333333333333333 cm\n0.1 0.2 0.30000000000000004 rg\n\
        /Fm Do\n1 0 0 RG\n1234567.5 -0.000001 m\n100000000000. 0.0025 l\nS\nq\n\
        9 0 0 9 60 60 cm\nBI/W 2/H 1/BPC 8/CS/G ID \x07\xf0 EI\nQ\n\
        /Span <</ActualText (A\\)\n) /E (ABC) /MCID 0>> BDC\nq\nBT\n/F0 12 Tf\n9 100.1 Td\n\
        [(a\\(b\\)c) -120 (AB)] TJ\n/Note BMC\n(\x07) Tj\nEMC\nET\nEMC\nQ\nQ\n";
    assert_eq!(
        String::from_utf8_lossy(&content),
        String::from_utf8_lossy(expected)
    );
    let counted = CleanReport {
        written: report.written.clone(),
        restores_added: 2,
        restores_dropped: 2,
        colours_dropped: 4,
        sequences_ended: 2,
        wrapped: 1,
        left: vec![],
    };
    assert_eq!((report.written.len(), &report), (2, &counted));

    let saved = editor.save(&WriteOptions {
        mode: tinker_pdf::WriteMode::Rewrite,
        ..WriteOptions::default()
    });
    written_support::rewritten("a cleaned page", &input, saved.clone());
    let hash = sha(&saved);
    assert_eq!(
        hash, CLEANED_DOCUMENT,
        "the cleaned document is not the bytes it was. If two targets disagree, \
         this is a determinism bug; if what a cleaning writes changed on purpose, \
         read the content first, then paste:\n\n\
         const CLEANED_DOCUMENT: &str = \"{hash}\";\n"
    );
}

/// What `an_outlined_page_is_the_same_bytes_on_every_target` hashes: the saved
/// file, recorded from the first target it runs on, which prints the line to
/// paste, and held on every other.
const OUTLINED_DOCUMENT: &str = "03034a6ca79d77e02bebc825297a5eeef27608a0222ba0cf1ac2f1c31c2f853d";

/// **Text drawn as outlines is the same bytes on every target** (ED-05.3): one page
/// and what the glyphs of it draw, by the SHA-256 of the file they are saved in. The
/// quadratics of an embedded face are raised to cubics and are filled, stroked and
/// clipped by, turned, raised and stretched; glyphs that overlap and let through what is
/// under them are one path; and the glyphs of a Type 3 font are what their procedures
/// draw, written out or as a form. Before it hashes, it holds the page to what it comes
/// to, so text that stays fails rather than becoming the pin.
#[test]
fn an_outlined_page_is_the_same_bytes_on_every_target() {
    use render_support::{raw_pdf, raw_stream};
    use tinker_pdf::outline_text::{self, OutlineOptions};
    use tinker_pdf::WriteOptions;

    let content = b"1 0 0 rg .2 .3 .4 RG .7 w BT /F0 24 Tf 10 160 Td (AB C) Tj 1 Tr (DE) Tj 2 Tr \
        3.3 Ts 7.7 -40.1 TD 130 Tz (FA) Tj 100 Tz 0 Ts 3 Tr (seen by nobody) Tj ET \
        q BT /F0 31.4 Tf 5 Tr .9 .2 -.3 1.1 12.3 70 Tm (BC) Tj ET 0 40 200 70 re f Q \
        q /Half gs BT 0 Tr /F0 40 Tf 100 120 Td [(E) 300 (E)] TJ ET Q \
        .1 .2 .7 rg BT 0 Tr /T3 21.3 Tf 10 10.1 Td (abc) Tj .9 .1 -.2 1.2 100 20 Tm [(c) -9 (b)] TJ ET";
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 4 0 R /Resources << \
          /Font << /F0 5 0 R /T3 8 0 R >> /ExtGState << /Half << /ca .5 >> >> >> >>"
            .to_vec(),
        raw_stream("", content),
    ];
    objects.extend(render_support::curvy_font_objects());
    objects.extend([
        b"<< /Type /Font /Subtype /Type3 /FontBBox [0 0 9 9] /FontMatrix [.11 0 0 .11 0 0] \
          /CharProcs << /a 9 0 R /b 10 0 R /c 11 0 R >> /FirstChar 97 /LastChar 99 \
          /Widths [9 9 9] /Encoding << /Differences [97 /a /b /c] >> \
          /Resources << /XObject << /Box 12 0 R >> >> >>"
            .to_vec(),
        raw_stream(
            "",
            b"9 0 d0 0 .5 0 rg 1 1 7.3 6 re f 0 0 .6 RG 2 2 m 6 7 l S",
        ),
        raw_stream(
            "",
            b"9 0 0 0 8 8 d1 1 0 0 rg 8 0 0 8 0 0 cm BI /W 8 /H 8 /IM true /F /AHx ID \
              3C42A58199A5423C> EI",
        ),
        raw_stream("", b"9 0 d0 /Box Do"),
        raw_stream(
            "/Type /XObject /Subtype /Form /BBox [0 0 8 8] /Resources << /Font << /F0 5 0 R >> >>",
            b".4 g 0 0 8 4 re f BT /F0 3 Tf 1 5 Td (D) Tj ET",
        ),
    ]);
    let input = raw_pdf(&objects);
    let document = Document::open(input.clone()).expect("it opens");
    let mut editor = document.editor();
    let report = outline_text::apply(&mut editor, &OutlineOptions::default());
    let report = report.expect("it reads back");
    assert_eq!(
        (report.outlined, report.dropped, report.left.len()),
        (18, 14, 0),
        "{report:?}"
    );
    let content = page_content(&editor, 0).remove(0).1;
    let content = String::from_utf8(content).expect("ASCII");
    let count = |operator: &str| content.lines().filter(|l| l.ends_with(operator)).count();
    let counted = ["BT", " Tj", " c", "f", "S", "B", "W", " Do", " EI"].map(count);
    assert_eq!(counted, [0, 0, 26, 4, 5, 2, 1, 2, 2], "{content}");

    let saved = editor.save(&WriteOptions {
        mode: tinker_pdf::WriteMode::Rewrite,
        garbage_collect: true,
        ..WriteOptions::default()
    });
    written_support::rewritten("a page of outlines", &input, saved.clone());
    let after = Document::open(saved.clone()).expect("what was saved opens");
    assert!(after.fonts().is_empty());
    let hash = sha(&saved);
    assert_eq!(
        hash, OUTLINED_DOCUMENT,
        "the document of outlines is not the bytes it was. If two targets disagree, \
         this is a determinism bug; if what a conversion writes changed on purpose, \
         read the content first, then paste:\n\n\
         const OUTLINED_DOCUMENT: &str = \"{hash}\";\n"
    );
}

// ---- two documents' text compared (ED-22.4) --------------------------------------

/// What `a_comparison_is_the_same_bytes_on_every_target` hashes: the report as
/// JSON, then as text. Recorded from the first target it runs on, which prints what
/// to paste, and held on every other.
const COMPARISON: &str = "c8f3b7be7d922c00621fae44385f414b41be22915f39e5d707d6be64eb1491fb";

/// **What two versions of a document differ in is the same bytes on every target**
/// (ED-22.4, `docs/features/content-and-text.md`, "Comparing two documents"): the
/// two versions of a lease in `testdata/versions/`, which differ by an edit of each
/// class, compared, and the comparison written out in both its forms. The JSON has
/// each change's quads and how its words are set, so where the words stand and how
/// they are read is hashed with what became of them. The standard faces' widths are
/// in every build, so each build writes the same.
///
/// Before it hashes, it holds the changes to be the edits, by their class and by the
/// words the new version has for them, so a comparison that misses one fails rather
/// than becomes the pin.
#[test]
fn a_comparison_is_the_same_bytes_on_every_target() {
    use tinker_pdf::ChangeClass::{Delete, Format, Insert, Move, Replace};
    use tinker_pdf::ComparisonFormat;

    let [old, new] = [
        &include_bytes!("../../../testdata/versions/lease-1.pdf")[..],
        &include_bytes!("../../../testdata/versions/lease-2.pdf")[..],
    ]
    .map(|bytes| Document::open(bytes).expect("it opens"));
    let comparison = old.compare_text(&new).expect("they are compared");
    assert_eq!(comparison.warnings, []);
    let changes = comparison.changes.iter();
    let found: Vec<_> = changes.map(|c| (c.class, c.new.text.as_str())).collect();
    let notice = "Either of them may end this lease by three months' notice in writing.";
    let roof = "The landlord keeps the roof, the gutters and all walls in good repair.";
    let garden = "The garden is for both houses, and each of them cuts half of the grass.";
    let edits = [
        (Replace, "two years"),
        (Replace, "1,200"),
        (Insert, "in advance,"),
        (Delete, ""),
        (Format, notice),
        (Move, roof),
        (Replace, "all"),
        (Insert, garden),
    ];
    assert_eq!(found, edits);

    let mut report = comparison.serialize(ComparisonFormat::Json);
    report += &comparison.serialize(ComparisonFormat::Text);
    let hash = sha(report.as_bytes());
    assert!(
        hash == COMPARISON,
        "the comparison is not the bytes it was. If two targets disagree, this is a \
         determinism bug; if what is compared or how it is written changed on purpose, \
         read the report first, then paste:\n\n\
         const COMPARISON: &str = \"{hash}\";\n"
    );
}

// ---- two documents compared by their pictures (ED-23.5) ---------------------------

/// What `an_overlay_of_two_pages_is_the_same_on_every_target` hashes: the comparison
/// as JSON, then as text, then the picture of the pages that differ. Recorded from
/// the first target it runs on, which prints what to paste, and held on every other.
const OVERLAY_OF_TWO_PAGES: &str =
    "97b753fe430ed3630f33f1c58781c46234274cc9715cff880b35fa01f96f55e4";

/// **Where two versions of a page look different, and the picture of it, are the same
/// on every target** (ED-23.5, `docs/features/rendering.md`, "Two pages compared by
/// their pictures"): a sheet is put in before the two pages of a document, and the
/// first of them has all that is on it a little further on, a figure that is another,
/// a curve in another colour, a square elsewhere, a picture that is gone, one that
/// came, and a date that is not compared. The report has which pages are compared,
/// how far the one was found to be shifted, each region and each thing. The text is
/// drawn with a committed face, so each build makes the same.
///
/// Before it hashes, it holds the pairs, the shift and the things to what was done,
/// and the picture to have each of its three colours.
#[test]
fn an_overlay_of_two_pages_is_the_same_on_every_target() {
    use tinker_pdf::{ComparisonFormat, IgnoredRegion, ImageData, VisualOptions, VisualPair};

    let version = |is_new: bool| {
        let mut builder = DocumentBuilder::new();
        assert!(builder.add_embedded_font(b"F0", b"LiberationSans", &hinted_face()));
        let samples: Vec<u8> = (0..48u8).map(|at| at.wrapping_mul(37)).collect();
        let picture = ImageData::Rgb8 {
            width: 4,
            height: 4,
            data: &samples,
        };
        assert!(builder.add_image(b"Im0", &picture));
        let line = |page: &mut tinker_pdf::PageBuilder, y: f64, text: &str| {
            page.text(b"F0", 9.0, 20.0, y, text);
        };
        if is_new {
            builder.add_page(200.0, 150.0, |page| {
                line(page, 70.0, "A sheet put in before")
            });
        }
        builder.add_page(200.0, 150.0, |page| {
            let (moved, figure, date, square, curve) = if is_new {
                (
                    "1 0 0 1 3.4 -2.3 cm\n",
                    "950",
                    "3 April",
                    60,
                    "0.7 0.2 0.5 RG",
                )
            } else {
                ("", "900", "12 March", 20, "0.2 0.6 0.4 RG")
            };
            page.raw(moved.as_bytes());
            line(page, 130.0, &format!("The rent is {figure} pounds a year"));
            line(page, 118.0, "and is payable on the first day");
            line(page, 106.0, "of each quarter, in advance.");
            page.text(b"F0", 9.0, 150.0, 130.0, date);
            page.raw(format!("0.1 0.3 0.7 rg {square} 70 20 20 re f\n").as_bytes());
            page.raw(format!("3 w {curve} 20 20 m 60 80 120 5 180 50 c S\n").as_bytes());
            if is_new {
                page.image(b"Im0", 140.0, 70.0, 24.0, 24.0);
            } else {
                page.image(b"Im0", 100.0, 72.0, 30.0, 18.0);
            }
        });
        builder.add_page(200.0, 150.0, |page| {
            line(page, 130.0, "The garden is for both houses.");
            line(page, 118.0, "Each of them cuts half of it.");
        });
        Document::open(built("a version of the compared document", builder)).expect("it opens")
    };
    let (old, new) = (version(false), version(true));
    let mut options = VisualOptions {
        align: 8.0,
        objects: true,
        ignored: vec![IgnoredRegion {
            page: Some(0),
            rect: (145.0, 126.0, 196.0, 140.0),
        }],
        ..VisualOptions::default()
    };
    options.render.scale = 1.5;

    let comparison = old.compare_visually(&new, &options).expect("both are read");
    let [VisualPair::Added(0), VisualPair::Compared(changed), VisualPair::Compared(same)] =
        &comparison.pages[..]
    else {
        panic!("{comparison:?}");
    };
    assert_eq!((changed.old.page, changed.new.page), (0, 1));
    assert_eq!((same.old.page, same.new.page), (1, 2));
    assert!(
        same.is_same() && !changed.regions.is_empty(),
        "{comparison:?}"
    );
    let (across, down) = changed.shift;
    let near = |found: f64, by: f64| (found - by).abs() * 1.5 < 1.0 / 32.0;
    assert!(near(across, 3.4) && near(down, 2.3), "{:?}", changed.shift);
    let objects = changed.objects.as_ref().expect("they were asked for");
    let changes = objects.changes.iter();
    let mut found: Vec<_> = changes
        .map(|c| format!("{:?} {:?}", c.change, c.kind))
        .collect();
    found.sort_unstable();
    let done = [
        "Added Image",
        "Added Text(\"5\")",
        "Altered Path",
        "Moved Path",
        "Removed Image",
        "Removed Text(\"0\")",
    ];
    assert_eq!(found, done);

    let pages = old.page(0).zip(new.page(1)).expect("the pages");
    let (page, overlay) = pages.0.compare_overlaid(&pages.1, &options);
    assert_eq!(&page, changed);
    let colours = options.colours;
    for colour in [colours.old, colours.new, colours.both] {
        let count = overlay
            .data
            .chunks_exact(3)
            .filter(|pixel| **pixel == colour)
            .count();
        assert!(count > 20, "{count} of {colour:?}");
    }

    let mut hashed = comparison.serialize(ComparisonFormat::Json).into_bytes();
    hashed.extend_from_slice(comparison.serialize(ComparisonFormat::Text).as_bytes());
    hashed.extend_from_slice(&overlay.width.to_be_bytes());
    hashed.extend_from_slice(&overlay.height.to_be_bytes());
    hashed.extend_from_slice(&overlay.data);
    let hash = sha(&hashed);
    assert_eq!(
        hash, OVERLAY_OF_TWO_PAGES,
        "the comparison is not what it was. If two targets disagree, this is a \
         determinism bug; if what is compared, how it is written or how a page is \
         drawn changed on purpose, look at the picture first, then paste:\n\n\
         const OVERLAY_OF_TWO_PAGES: &str = \"{hash}\";\n"
    );
}

// ---- a document with pages laid on its pages (ED-10) ------------------------------

/// What `an_overlaid_document_is_the_same_on_every_target` hashes: the saved
/// document and the pixels of its pages, recorded from the first target it runs
/// on, which prints the line to paste, and held on every other.
const OVERLAID_DOCUMENT: &str = "50b80153ff984df308c73006281e59e3ea286f7bad687399919a01fd2c162972";

/// **Pages laid on the pages of a document are the same bytes and the same
/// pixels on every target** (ED-10.3): two pages, one of them cropped, turned,
/// of another unit than a point and with an annotation, laid in a layer on four,
/// of which one is cropped and turned, by a map that repeats them. The document
/// is saved and each page rendered. What it holds is where each is laid and how
/// large, by the sizes both are shown at, and what of a page is brought along.
/// Before it hashes, it holds the map to be the pairs it stands for and every
/// page to look otherwise than it did.
#[test]
fn an_overlaid_document_is_the_same_on_every_target() {
    use tinker_pdf::overlay::{Overlay, PageMap, Scale};
    use tinker_pdf::page_ranges::PageRanges;

    let laid = Document::open(render_support::raw_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 2 /Kids [3 0 R 4 0 R] >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 90 60] /CropBox [5 5 85 55] /Rotate 90 \
          /UserUnit 1.5 /Contents 5 0 R /Annots [7 0 R] >>"
            .to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 80] /Contents 6 0 R >>".to_vec(),
        render_support::raw_stream(
            "",
            b"0.1 0.5 0.3 rg 20 10 m 40 50 60 50 80 10 c f \
              2 w 0.7 0 0 RG 10 50 m 30 20 50 20 84 52 c S",
        ),
        render_support::raw_stream(
            "",
            b"[7 3] 2 d 3 w 0.2 0.2 0.9 RG 12 12 76 56 re S 0.9 0.8 0.1 rg 30 30 m 50 70 l 70 30 l f",
        ),
        b"<< /Type /Annot /Subtype /Square /Rect [50 30 78 50] /F 4 /AP << /N 8 0 R >> >>".to_vec(),
        render_support::raw_stream(
            "/Type /XObject /Subtype /Form /BBox [0 0 20 10] /Matrix [0.8 0.6 -0.6 0.8 0 0]",
            b"0.6 0 0.6 rg 0 0 20 10 re f 1 g 4 3 12 4 re f",
        ),
    ]));
    let laid = laid.expect("it opens");
    let mut builder = DocumentBuilder::new();
    for (number, turn) in [(0, 0), (1, 90), (2, 0), (3, 180)] {
        let mut page = builder.begin_page(240.0, 160.0);
        page.fill_rect(20.0, 20.0, 40.0 + 30.0 * f64::from(number), 60.0, 0.85);
        if turn == 90 {
            page.set_crop_box(12.0, 8.0, 230.0, 150.0);
        }
        page.set_rotation(turn);
        builder.push_page(page);
    }
    let input = built("the overlay fingerprint's document", builder);
    let document = Document::open(input.clone()).expect("it opens");

    let list = |raw: &str| PageRanges::parse(raw).expect("a list");
    let overlay = Overlay {
        scale: Scale::Within(0.6),
        at: [0.25, 0.8],
        offset: [4.5, -3.25],
        layer: Some("Laid".to_string()),
        ..Overlay::over(PageMap {
            from: list("2"),
            to: list("4,1-3"),
            repeat: Some(list("1-2")),
        })
    };
    let pairs = overlay.map.pairs(2, 4);
    assert_eq!(pairs, [(1, 3), (0, 0), (1, 1), (0, 2)]);
    let mut editor = document.editor();
    let on = overlay.lay(&mut editor, &laid).expect("they are laid");
    assert_eq!(on, [0, 1, 2, 3]);

    let saved = editor.save(&tinker_pdf::WriteOptions::default());
    let made = written_support::rewritten("the overlay fingerprint's file", &input, &saved);
    let mut hashed = saved;
    let options = RenderOptions {
        scale: 1.5,
        ..RenderOptions::default()
    };
    for index in 0..4 {
        let [had, bitmap] = [&document, &made].map(|of| {
            let page = of.page(index).expect("the page");
            page.render(&options)
        });
        assert_eq!((bitmap.width, bitmap.height), (had.width, had.height));
        assert_ne!(bitmap.data, had.data, "page {index} looks as it did");
        hashed.extend_from_slice(&bitmap.width.to_be_bytes());
        hashed.extend_from_slice(&bitmap.height.to_be_bytes());
        hashed.extend_from_slice(&bitmap.data);
    }

    let hash = sha(&hashed);
    assert_eq!(
        hash, OVERLAID_DOCUMENT,
        "the pages laid are not what they were. If two targets disagree, this \
         is a determinism bug; if how they are placed, written or drawn changed \
         on purpose, read the pages first, then paste:\n\n\
         const OVERLAID_DOCUMENT: &str = \"{hash}\";\n"
    );
}

// ---- pages on a sheet of paper (ED-08) ---------------------------------------------

/// What `an_imposed_sheet_is_the_same_on_every_target` hashes: the saved document
/// of one sheet and its pixels, recorded from the first target it runs on, which
/// prints the line to paste, and held on every other.
const IMPOSED_SHEET: &str = "dedd67c2aacc7d9ae6ef80f94bf34b19c48302da5a800b969748db5c00ff1bce";

/// **Pages put on a sheet are the same bytes and the same pixels on every
/// target** (ED-08.6): four pages of three sizes, one of them turned and one
/// cropped, on one side of A4 paper with margins and gaps, a line around each,
/// and with crop marks and registration marks as a poster's sheets have them. The
/// document is saved and the sheet rendered. What it holds is where each page is
/// put, which is worked out of the sizes of the paper and of the pages, how its
/// marks are drawn, and what of each page is brought along. Before it hashes, it
/// holds the sheet to have four pages and every kind of mark.
#[test]
fn an_imposed_sheet_is_the_same_on_every_target() {
    use tinker_pdf::geometry::{Insets, PaperSize};
    use tinker_pdf::impose::{impose, Grid, Mark, Poster, PosterSize};

    let mut builder = DocumentBuilder::new();
    for (number, [width, height]) in [[200.0, 150.0], [120.0, 180.0], [200.0, 150.0], [90.0, 90.0]]
        .into_iter()
        .enumerate()
    {
        let mut page = builder.begin_page(width, height);
        page.fill_rect(8.0, 8.0, width / 2.0, height / 3.0, 0.2 * number as f64);
        page.raw(
            b"0.8 0.3 0.1 rg 60 40 m 90 88 30 80 20 60 c h f 0 0.4 0.7 RG 3 w 10 80 m 80 12 l S",
        );
        if number == 1 {
            page.set_rotation(90);
        }
        if number == 2 {
            page.set_crop_box(12.0, 9.0, 180.0, 140.0);
        }
        builder.push_page(page);
    }
    let input = built("the imposition fingerprint's document", builder);
    let document = Document::open(input).expect("it opens");
    let every = [0, 1, 2, 3];

    let grid = Grid {
        margins: Insets::all(30.0),
        gaps: [11.0, 7.5],
        border: Some(0.75),
        ..Grid::n_up(4, PaperSize::A4)
    };
    let mut sheets = grid.sheets(&document, &every).expect("a sheet");
    assert_eq!(sheets.len(), 1);
    let poster = Poster {
        margins: Insets::all(30.0),
        ..Poster::of(
            PosterSize::Sheets {
                columns: 2,
                rows: 2,
            },
            sheets[0].paper,
        )
    };
    let cut = poster.sheets(&document, &every[..1]).expect("sheets");
    sheets[0].marks.extend(cut[0].marks.iter().copied());
    sheets[0].trim = cut[0].trim;
    assert_eq!(sheets[0].pages.len(), 4);
    let many = |kind: fn(&Mark) -> bool| sheets[0].marks.iter().filter(|mark| kind(mark)).count();
    assert_eq!(many(|mark| matches!(mark, Mark::Border { .. })), 4);
    assert_eq!(many(|mark| matches!(mark, Mark::Crop { .. })), 8);
    assert_eq!(many(|mark| matches!(mark, Mark::Registration { .. })), 4);

    let editor = impose(&document, &sheets).expect("it is drawn");
    let saved = editor.save(&tinker_pdf::WriteOptions::default());
    let made = written_support::authored("the imposition fingerprint's file", saved.clone());
    let options = RenderOptions {
        scale: 1.5,
        ..RenderOptions::default()
    };
    let bitmap = made.page(0).expect("the sheet").render(&options);
    let mut hashed = saved;
    hashed.extend_from_slice(&bitmap.width.to_be_bytes());
    hashed.extend_from_slice(&bitmap.height.to_be_bytes());
    hashed.extend_from_slice(&bitmap.data);

    let hash = sha(&hashed);
    assert_eq!(
        hash, IMPOSED_SHEET,
        "the sheet is not what it was. If two targets disagree, this is a \
         determinism bug; if how pages are placed, written or drawn changed on \
         purpose, read the sheet first, then paste:\n\n\
         const IMPOSED_SHEET: &str = \"{hash}\";\n"
    );
}

/// What `a_recoloured_page_is_the_same_bytes_on_every_target` hashes: the file saved for
/// each of the spaces, one after another, recorded from the first target it runs on, which
/// prints the line to paste, and held on every other.
const RECOLOURED_DOCUMENT: &str =
    "f23b862db64a755381e9fe0041ad75ec6dd319122ad0bf954c6a237e294dbe8e";

/// **A recoloured page is the same bytes on every target** (ED-06a.4): one page stated in
/// each of the device spaces, by the SHA-256 of the files it is saved in. Its colours are of
/// the others, of a calibrated space, of L\*a\*b\* and of a profile; operators state them,
/// samples, a palette, ramps that go by a calculator and by a table, a mesh that is divided,
/// and what stands for a spot. Before it hashes, it holds the page to how much of it was
/// converted, so one that stays fails rather than becoming the pin.
#[test]
fn a_recoloured_page_is_the_same_bytes_on_every_target() {
    use render_support::{intent_lut_profile, raw_pdf, raw_stream};
    use tinker_pdf::recolour::{self, DeviceSpace, RecolourOptions};
    use tinker_pdf::WriteOptions;

    let light = "[/CalRGB << /WhitePoint [.9505 1 1.089] /Gamma [2.2 1.8 2.4] >>]";
    let lab = "[/Lab << /WhitePoint [.9505 1 1.089] /Range [-90 90 -90 90] >>]";
    let ramp = |ends: &str, n: &str| format!("<< /FunctionType 2 /Domain [0 1] {ends} /N {n} >>");
    let axial = |space: &str, function: &str| {
        format!("<< /ShadingType 2 /Coords [0 0 90 0] /ColorSpace {space} /Function {function} >>")
    };
    let page = format!(
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 4 0 R /Resources << \
         /ColorSpace << /Light {light} /Lab {lab} /Of [/ICCBased 5 0 R] /Spot [/Separation \
         /Spot {lab} {}] >> /XObject << /Im0 6 0 R /Im1 7 0 R >> \
         /Shading << /Sh0 {} /Sh1 {} /Sh2 {} /Sh3 8 0 R >> >> >>",
        ramp("/C0 [100 0 0] /C1 [40 60 -50]", "1"),
        axial(
            "/DeviceCMYK",
            &ramp("/C0 [0 .2 .9 0] /C1 [.9 .1 0 .4]", "1.7")
        ),
        axial(light, &ramp("/C0 [.1 .9 .3] /C1 [.8 .2 .7]", "1")),
        axial(
            "[/ICCBased 5 0 R]",
            &ramp("/C0 [.9 .1 .3] /C1 [.2 .8 .7]", "1.3")
        ),
    );
    let content = b".1 .2 .3 rg 0 0 20 20 re f 0 .5 1 .1 k 20 0 20 20 re f \
        /Light cs .3 .6 .2 scn 40 0 20 20 re f /Lab CS 50 20 -30 SCN 4 w 62 2 16 16 re S \
        /Of cs .2 .4 .7 scn 80 0 20 20 re f /Spot cs .7 scn 100 0 20 20 re f \
        q 40 0 0 40 0 30 cm /Im0 Do Q q 40 0 0 40 50 30 cm /Im1 Do Q \
        q 0 80 90 20 re W n /Sh0 sh Q q 0 110 90 20 re W n /Sh1 sh Q \
        q 0 140 90 20 re W n /Sh2 sh Q q 1 0 0 1 100 80 cm /Sh3 sh Q";
    let image = "/Type /XObject /Subtype /Image /Width 4 /Height 4";
    let deep: Vec<u8> = (0..96u32).map(|at| (at * at * 7 % 251) as u8).collect();
    let mesh =
        b"\x00\0\0\0\0\x20\xE0\x40\x00\xFF\xFF\0\0\xE0\x30\xC0\x00\x80\0\xFF\xFF\x80\xF0\x10";
    let input = raw_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        page.into_bytes(),
        raw_stream("", content),
        raw_stream("/N 3", &intent_lut_profile()),
        raw_stream(
            &format!("{image} /BitsPerComponent 16 /ColorSpace {light}"),
            &deep,
        ),
        raw_stream(
            &format!(
                "{image} /BitsPerComponent 2 /ColorSpace [/Indexed {lab} 3 <30A0508060C0E08070B02090>]"
            ),
            b"\x1B\x72\xC6\x4E",
        ),
        raw_stream(
            &format!(
                "/ShadingType 4 /ColorSpace {lab} /BitsPerCoordinate 16 /BitsPerComponent 8 \
                 /BitsPerFlag 8 /Decode [0 90 0 90 30 80 -40 40 -40 40]"
            ),
            mesh,
        ),
    ]);
    let document = Document::open(input.clone()).expect("it opens");
    let mut all = Vec::new();
    for (to, converted) in [
        (DeviceSpace::Gray, (5, 2, 4)),
        (DeviceSpace::Rgb, (2, 1, 2)),
        (DeviceSpace::Cmyk, (4, 2, 3)),
    ] {
        let mut editor = document.editor();
        let report = recolour::apply(&mut editor, &RecolourOptions::to(to));
        let report = report.expect("it reads back");
        let counted = (report.colours, report.images, report.shadings);
        assert_eq!((counted, report.colorants), (converted, 1), "{to:?}");
        assert!(report.left.is_empty(), "{to:?}: {report:?}");
        assert!(report.deviation > 0.0, "{to:?}: nothing went by a table");
        let saved = editor.save(&WriteOptions {
            mode: tinker_pdf::WriteMode::Rewrite,
            garbage_collect: true,
            ..WriteOptions::default()
        });
        written_support::rewritten("a recoloured page", &input, saved.clone());
        all.extend_from_slice(&saved);
    }
    let hash = sha(&all);
    assert_eq!(
        hash, RECOLOURED_DOCUMENT,
        "the recoloured documents are not the bytes they were. If two targets disagree, \
         this is a determinism bug; if what a recolouring writes changed on purpose, \
         read the content first, then paste:\n\n\
         const RECOLOURED_DOCUMENT: &str = \"{hash}\";\n"
    );
}

/// What `a_trimmed_page_is_the_same_bytes_on_every_target` hashes: the saved file, recorded
/// from the first target it runs on, which prints the line to paste, and held on every other.
const TRIMMED_DOCUMENT: &str = "414621d38e9c4d42cffcb37937b83d3da0eb833b60641c4c7dda504038596089";

/// **A trimmed page is the same bytes on every target** (ED-07.4): one page trimmed to its
/// crop box with margins and then cropped to what it draws, by the SHA-256 of the file it is
/// saved in. Text in an embedded face stands at an angle, and where a run of it goes the next
/// one is placed anew; paths, an image and a shading are inside, outside and across the edge;
/// and a form that is drawn twice is another at each place. Before it hashes, it holds the
/// page to how much of it was taken out, so one that stays fails rather than becoming the
/// pin.
#[test]
fn a_trimmed_page_is_the_same_bytes_on_every_target() {
    use render_support::{raw_pdf, raw_stream};
    use tinker_pdf::trim::{self, CropOptions, TrimArea, TrimMargins, TrimOptions};
    use tinker_pdf::{PageBoundary, WriteOptions};

    let content =
        b"q .3 .4 .5 rg 5 5 20 20 re f 30.3 50 40 60.7 re f 100 70 m 175 75 l 130 90 l h S Q \
        1 0 0 rg BT /F0 21.7 Tf .9 .3 -.3 .9 8 60 Tm (A) Tj (BC A) Tj [(BA) -120.5 (B)] TJ \
        7.3 -90 Td (CAB) Tj ET \
        q 30 0 0 30 2 150 cm /Im Do Q q 25.5 0 0 25.5 60 125 cm /Im Do Q \
        /Fm Do q .5 .1 -.1 .5 90 20 cm /Fm Do Q \
        q 100 120 90 30 re W n /Sh sh Q";
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /CropBox [10 10 190 195] \
          /Contents 4 0 R /Resources << /Font << /F0 5 0 R >> /XObject << /Im 8 0 R /Fm 9 0 R >> \
          /Shading << /Sh << /ShadingType 2 /Coords [100 0 190 0] /ColorSpace /DeviceRGB \
          /Function << /FunctionType 2 /Domain [0 1] /C0 [1 0 0] /C1 [0 .3 1] /N 1.5 >> >> >> >> >>"
            .to_vec(),
        raw_stream("", content),
    ];
    objects.extend(render_support::curvy_font_objects());
    objects.extend([
        raw_stream(
            "/Type /XObject /Subtype /Image /Width 2 /Height 2 /BitsPerComponent 8 \
             /ColorSpace /DeviceGray",
            &[20, 90, 160, 230],
        ),
        raw_stream(
            "/Type /XObject /Subtype /Form /BBox [0 0 150 120] /Matrix [1 0 0 1 3 0]",
            b"0 .5 0 rg 2 30 20 9 re f 60.5 100 20 11.1 re f 0 0 .7 RG 3 w 40 60 m 60 30 80 90 99 60 c S",
        ),
    ]);
    let input = raw_pdf(&objects);
    let document = Document::open(input.clone()).expect("it opens");
    let mut editor = document.editor();
    let margins = TrimMargins {
        left: -20.0,
        bottom: -30.5,
        right: -20.0,
        top: -40.0,
    };
    let area = TrimArea::PageBox(PageBoundary::CropBox, margins);
    let report = trim::apply(&mut editor, &TrimOptions::to(area)).expect("it reads back");
    assert_eq!((report.removed, report.clipped), (4, 5), "{report:?}");
    assert_eq!(report.left, []);
    let report = trim::auto_crop(&mut editor, &CropOptions::with_margin(1.5));
    let report = report.expect("it reads back");
    assert_eq!(
        (report.cropped.len(), report.left.len()),
        (1, 0),
        "{report:?}"
    );

    let saved = editor.save(&WriteOptions {
        mode: tinker_pdf::WriteMode::Rewrite,
        garbage_collect: true,
        ..WriteOptions::default()
    });
    written_support::rewritten("a trimmed page", &input, saved.clone());
    let hash = sha(&saved);
    assert_eq!(
        hash, TRIMMED_DOCUMENT,
        "the trimmed document is not the bytes it was. If two targets disagree, \
         this is a determinism bug; if what a trimming writes changed on purpose, \
         read the content first, then paste:\n\n\
         const TRIMMED_DOCUMENT: &str = \"{hash}\";\n"
    );
}

/// What `the_frames_of_a_transition_are_the_same_on_every_target` hashes: the frames,
/// one after another, recorded from the first target it runs on, which prints the line
/// to paste, and held on every other.
const TRANSITION_FRAMES: &str = "43e45b57afcd152fea1b08685a638fc478a60da1bcd9e2c3a1d1ad1610ac79c6";

/// **The frames of a transition are the same pixels on every target** (ED-19.3): two
/// pages of shapes, which have one of them in common, and every style of 12.4.4 between
/// them with each thing it goes by, three frames of each, over a page with an alpha at
/// a byte a component and at two. What it holds is which pixel changes when, which is
/// worked out of the size of the screen and the step, and how two colours are mixed.
/// Before it hashes, it holds each frame but a cut's to be neither page.
#[test]
fn the_frames_of_a_transition_are_the_same_on_every_target() {
    use tinker_pdf::{
        transitions, PixelFormat, TransitionDirection, TransitionLines, TransitionMotion,
        TransitionStyle,
    };

    let mut builder = tinker_pdf::DocumentBuilder::new();
    for own in [
        "0 0.3 0.7 RG 5 w 20 45 m 40 5 60 60 90 12 c S",
        "0.1 0.6 0.3 rg 45 8 m 92 15 l 60 50 l f",
    ] {
        let content = format!("0.9 0.4 0.1 rg 5 5 30 35 re f {own}");
        builder.add_page(97.0, 55.0, |page| page.raw(content.as_bytes()));
    }
    let input = built("the transition fingerprint's document", builder);
    let document = Document::open(input).expect("it opens");

    let mut styles = vec![
        TransitionStyle::Replace,
        TransitionStyle::Dissolve,
        TransitionStyle::Fade,
    ];
    let motions = [TransitionMotion::Inward, TransitionMotion::Outward];
    for lines in [TransitionLines::Horizontal, TransitionLines::Vertical] {
        styles.push(TransitionStyle::Blinds { lines });
        styles.extend(motions.map(|motion| TransitionStyle::Split { lines, motion }));
    }
    styles.extend(motions.map(|motion| TransitionStyle::Box { motion }));
    for direction in TransitionDirection::ALL {
        styles.extend([
            TransitionStyle::Wipe { direction },
            TransitionStyle::Glitter { direction },
            TransitionStyle::Push { direction },
            TransitionStyle::Cover { direction },
            TransitionStyle::Uncover { direction },
        ]);
    }
    for motion in motions {
        for (direction, scale, opaque) in [
            (None, 0.3, false),
            (Some(TransitionDirection::LeftToRight), 1.0, true),
            (Some(TransitionDirection::TopToBottom), 1.7, false),
        ] {
            styles.push(TransitionStyle::Fly {
                motion,
                direction,
                scale,
                opaque,
            });
        }
    }

    let mut hashed = Vec::new();
    for format in [PixelFormat::Rgba8, PixelFormat::Rgba16] {
        let options = RenderOptions {
            format,
            transparent: true,
            ..RenderOptions::default()
        };
        let [old, new] = [0, 1].map(|page| {
            let page = document.page(page).expect("it is there");
            page.render(&options)
        });
        for style in &styles {
            for at in [2, 3, 5] {
                let frame = transitions::frame(style, &old, &new, at, 7).expect("they are alike");
                let is_cut = *style == TransitionStyle::Replace;
                assert!(frame.data != old.data, "{style:?} at {at}");
                assert_eq!(frame.data == new.data, is_cut, "{style:?} at {at}");
                hashed.extend_from_slice(&frame.data);
            }
        }
    }
    let hash = sha(&hashed);
    assert_eq!(
        hash, TRANSITION_FRAMES,
        "the frames are not what they were. If two targets disagree, this is a \
         determinism bug; if what a frame has changed on purpose, look at the frames \
         first, then paste:\n\n\
         const TRANSITION_FRAMES: &str = \"{hash}\";\n"
    );
}

// ---- pictures made an archival document (ED-41) ----------------------------------------

/// What `archived_pictures_are_the_same_on_every_target` hashes: the document and
/// the pixels of its pages, recorded from the first target it runs on, which prints
/// the line to paste, and held on every other.
const ARCHIVED_PICTURES: &str = "4040c6d8d30f7ef56e0e0565d7b461fbcfa1af5b07dac2e08f4fd09a73a9d612";

/// **Picture files made a document of PDF/A-2B are the same bytes and the same
/// pixels on every target** (ED-41.4): a fax whose rows are closer together than
/// its columns, a photograph that says it is on its side and how large it is, a
/// drawing with an alpha channel, and a JPEG 2000 codestream, each on a page of its
/// size. What it holds is how large each page is, which is worked out of the
/// resolution its file states, how the picture is turned on it, and what of the
/// file is the image's. Before it hashes, it holds the document to its claim and
/// each page to its size and its image.
#[test]
fn archived_pictures_are_the_same_on_every_target() {
    use tinker_pdf::{
        ArchivalLevel, ArchivalPart, ArchivalProfile, DeviceSpace, ImagePages, PictureFile,
    };
    use tinker_pdf_filters::{
        ccitt_g4_encode, jpeg_encode, jpx_encode, png_encode_samples, tiff_fax, CcittParams,
        CcittSource, JpegOptions, JpegSource, JpegSourceColour, JpxColour, JpxContainer,
        JpxOptions, JpxSource, PngFormat, TiffFax,
    };

    let (columns, rows) = JBIG2_PRINT;
    let print = jbig2_print();
    let coded = ccitt_g4_encode(&CcittSource {
        columns,
        rows,
        black_is_1: true,
        stride: print.len() / rows as usize,
        end_of_block: false,
        data: &print,
    });
    let fax = tiff_fax(&TiffFax {
        data: &coded.expect("the print encodes"),
        params: CcittParams {
            k: -1,
            columns,
            rows,
            end_of_block: false,
            ..CcittParams::default()
        },
        width: columns,
        height: rows,
        resolution: Some([204.0, 196.0]),
    });

    let (width, height) = JPEG_PICTURE;
    let photograph = jpeg_encode(
        &JpegSource {
            width,
            height,
            colour: JpegSourceColour::Rgb,
            stride: width as usize * 3,
            data: &jpeg_picture(3),
        },
        &JpegOptions::default(),
    );
    let mut photograph = photograph.expect("the picture encodes");
    // An Exif segment, big-endian: turned a quarter to the right (`Orientation` 6)
    // and 230 samples to an inch across and 110 down.
    let exif = [
        &b"\xFF\xE1\0\x4AExif\0\0MM\0\x2A\0\0\0\x08\0\x03"[..],
        b"\x01\x12\0\x03\0\0\0\x01\0\x06\0\0",
        b"\x01\x1A\0\x05\0\0\0\x01\0\0\0\x32",
        b"\x01\x1B\0\x05\0\0\0\x01\0\0\0\x3A",
        b"\0\0\0\0",
        b"\0\0\0\xE6\0\0\0\x01\0\0\0\x6E\0\0\0\x01",
    ]
    .concat();
    photograph.splice(2..2, exif);

    let samples = jpeg_picture(4);
    let format = PngFormat {
        width,
        height,
        colour_type: 6,
        bit_depth: 8,
        palette: &[],
        transparency: None,
        profile: None,
    };
    let drawing = png_encode_samples(&format, width as usize * 4, &samples);

    let (across, down) = JPX_PICTURE;
    let samples: Vec<u8> = jpx_picture(3, 8).into_iter().map(|n| n as u8).collect();
    let codestream = jpx_encode(
        &JpxSource {
            width: across,
            height: down,
            components: 3,
            precision: 8,
            signed: false,
            colour: JpxColour::Unstated,
            stride: across as usize * 3,
            data: &samples,
        },
        &JpxOptions {
            container: JpxContainer::Codestream,
            ..JpxOptions::default()
        },
    );

    let mut builder = DocumentBuilder::archival(ArchivalProfile {
        part: ArchivalPart::Two,
        level: Some(ArchivalLevel::B),
        destination_profile: tinker_pdf::SRGB_PROFILE.to_vec(),
        destination_space: DeviceSpace::Rgb,
        output_condition: "sRGB IEC 61966-2-1".to_owned(),
        language: None,
    });
    let pages = ImagePages {
        dpi: 130.0,
        ..ImagePages::default()
    };
    for file in [
        fax.expect("a TIFF holds it"),
        photograph,
        drawing.expect("the drawing encodes"),
        codestream.expect("the picture encodes"),
    ] {
        let file = PictureFile::read(&file).expect("it opens");
        assert_eq!(builder.add_image_pages(&file, &pages), Ok(1));
    }
    let bytes = builder.finish_archival().expect("its profile is met");
    let document = written_support::authored("the archived pictures", &bytes);
    let flavour = document.validate_pdfa().flavour;
    assert_eq!(
        flavour.map(|flavour| flavour.to_string()).as_deref(),
        Some("PDF/A-2B")
    );

    // 72 units to an inch, to six places.
    let sizes = [
        (142.235294, 110.204082),
        (48.436364, 33.495652),
        (59.261538, 40.984615),
        (41.538462, 32.123077),
    ];
    let mut hashed = bytes;
    for (index, size) in (0u32..).zip(sizes) {
        let page = document.page(index).expect("the page");
        assert_eq!(page.size(), size, "page {index}");
        assert_eq!(page.images().len(), 1, "page {index}");
        let bitmap = page.render(&RenderOptions {
            scale: 1.5,
            ..RenderOptions::default()
        });
        hashed.extend_from_slice(&bitmap.width.to_be_bytes());
        hashed.extend_from_slice(&bitmap.height.to_be_bytes());
        hashed.extend_from_slice(&bitmap.data);
    }
    assert_eq!(document.page_count(), 4);

    let hash = sha(&hashed);
    assert_eq!(
        hash, ARCHIVED_PICTURES,
        "the pictures are not what they were. If two targets disagree, this is a \
         determinism bug; if how a picture is taken in, sized, written or drawn \
         changed on purpose, read the pages first, then paste:\n\n\
         const ARCHIVED_PICTURES: &str = \"{hash}\";\n"
    );
}

// ---- HTML in a box (ED-43) --------------------------------------------------------

/// What `html_in_a_box_is_the_same_on_every_target` hashes: the saved document and
/// the pixels of its page, recorded from the first target it runs on, which prints
/// the line to paste, and held on every other.
const HTML_IN_A_BOX: &str = "5d9ecca5746100a708e4269d3f552a83a64f23319901c49d20942b1cf4c24523";

/// **HTML in a box is the same bytes and the same pixels on every target**
/// (ED-43.1): a table and a paragraph with a link, in an embedded face, too long for
/// their box and made smaller until they fit, turned by no quarter, seen through, on
/// a cropped page that is shown on its side. What it holds is the scale that the
/// lines' lengths choose, where the box stands by the turn's own sine and cosine, and
/// the link's corners there. Before it hashes, it holds that the text was made
/// smaller and is read back.
#[cfg(feature = "html")]
#[test]
fn html_in_a_box_is_the_same_on_every_target() {
    use tinker_pdf::epub::read::{Resources, Unavailable};
    use tinker_pdf::HtmlBox;

    /// Answers every reference with a face.
    struct Own;
    impl Resources for Own {
        fn fetch(
            &mut self,
            _: &str,
            reference: &str,
            _: &tinker_pdf::epub::Limits,
        ) -> Result<(String, Vec<u8>), Unavailable> {
            let face =
                include_bytes!("../../tinker-pdf-font/data/liberation/LiberationSerif-Regular.ttf");
            Ok((reference.to_owned(), face.to_vec()))
        }
    }

    let mut builder = DocumentBuilder::new();
    let mut page = builder.begin_page(240.0, 160.0);
    page.fill_rect(60.0, 50.0, 80.0, 30.0, 0.4);
    page.set_crop_box(20.0, 10.0, 220.0, 150.0);
    builder.push_page(page);
    let input = built("the page to put a box on", builder);
    let document = Document::open(input.clone()).expect("it opens");
    let mut editor = document.editor();
    assert!(editor.rotate_page(0, 90));

    let mut how = HtmlBox::new([20.0, 50.0, 120.0, 130.0]);
    how.least_scale = 0.3;
    how.rotation = 33.0;
    how.opacity = 0.7;
    let laid = how.lay_out_with(
        "<table><tr><th>Due</th><td>9 March</td></tr><tr><th>Paid</th><td>120</td></tr></table>\
         <p>Of what was <a href=\"https://example.org/owed\">owed</a> nothing is left to be paid \
         by either of the two that signed for it.</p>",
        "@font-face { font-family: Own; src: url(serif.ttf) }
         body { margin: 4px; font-family: Own; font-size: 14px; line-height: 18px;
         background: #eef4d0 }
         table { border-collapse: collapse; width: 100% } p { margin: 6px 0 0 }
         th, td { border: 1px solid #406020; padding: 2px 4px; text-align: left }",
        &mut Own,
    );
    let laid = laid.expect("it is laid out");
    assert!((0.3..1.0).contains(&laid.scale()), "{}", laid.scale());
    laid.place(&mut editor, &[0]).expect("it is put there");

    let saved = editor.save(&tinker_pdf::WriteOptions::default());
    let made = written_support::rewritten("the page with a box on it", &input, &saved);
    let page = made.page(0).expect("the page");
    assert_eq!(page.links().len(), 1);
    let text = page.text().plain_text().replace('\n', " ");
    assert!(text.contains("signed for it."), "{text:?}");
    let bitmap = page.render(&RenderOptions {
        scale: 2.0,
        ..RenderOptions::default()
    });
    assert_eq!((bitmap.width, bitmap.height), (280, 400));
    let mut hashed = saved;
    hashed.extend_from_slice(&bitmap.width.to_be_bytes());
    hashed.extend_from_slice(&bitmap.height.to_be_bytes());
    hashed.extend_from_slice(&bitmap.data);

    let hash = sha(&hashed);
    assert_eq!(
        hash, HTML_IN_A_BOX,
        "HTML in a box is not what it was. If two targets disagree, this is a \
         determinism bug; if how it is laid out, made to fit, placed or drawn changed \
         on purpose, read the page first, then paste:\n\n\
         const HTML_IN_A_BOX: &str = \"{hash}\";\n"
    );
}

/// What `an_optimised_document_is_the_same_bytes_on_every_target` hashes: the saved file,
/// recorded from the first target it runs on, which prints the line to paste, and held on
/// every other.
const OPTIMISED_DOCUMENT: &str = "e903703b438f3cbd0a7fdc05a98410e7f600341dcca565d2fa4b82f120fe36d3";

/// **An optimised document is the same bytes on every target** (ED-24.6): one page written
/// by the preset that leaves the least, by the SHA-256 of the file it is saved in. Every
/// pass has something to do there: content that states its numbers at length, two
/// subsets of one face and a Type 1 program, a picture and its soft mask that are finer
/// than the preset leaves one, and a one-bit one of a few shapes that come again. Before it
/// hashes, it holds the save to what each pass did, so one that does nothing fails rather
/// than becoming the pin.
#[test]
fn an_optimised_document_is_the_same_bytes_on_every_target() {
    use render_support::{raw_pdf, raw_stream};
    use tinker_pdf::write::{save, Preset};
    use tinker_pdf::ImageCoding;

    // How many samples a side the picture and its mask have, and the one-bit image.
    const SIDE: u32 = 58;
    const SHAPES: u32 = 240;
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 120 60] /Contents 4 0 R /Resources << \
          /Font << /F0 5 0 R /F1 9 0 R /F2 13 0 R >> \
          /XObject << /Seen 16 0 R /Shapes 18 0 R >> >> >>"
            .to_vec(),
        raw_stream(
            "",
            b"q 1.000 0.000 0.000 1.000 0.000 0.000 cm q Q 0.500000 0.2500 0.750 rg \
              5.0000 5.00 20.500 10.2500 re f 30.10 5.0 m 45.123456 5.0 l 45.123456 15.654321 l h f Q \
              BT /F0 12.0 Tf 5.00 45.0 Td <0006> Tj <0007> Tj ET \
              BT /F1 12.0 Tf 45.00 45.0 Td <00080009> Tj ET \
              BT /F2 12.0 Tf 85.00 45.0 Td (A) Tj (B) Tj ET \
              q 12.0 0 0 12.0 5.0 25.0 cm /Seen Do Q q 18.0 0 0 18.0 25.0 22.0 cm /Shapes Do Q",
        ),
    ];
    // One face in two fonts, each with what a page of its own showed of it.
    let face = embed_support::sans();
    for (at, tag, glyphs) in [(5, "ABCDEF", [6, 7]), (9, "GHIJKL", [8, 9])] {
        let program = tinker_pdf_font::subset(&face.truetype(), &glyphs.into_iter().collect());
        let program = program.expect("the face is cut");
        let (cid_font, descriptor, stream) = (at + 1, at + 2, at + 3);
        objects.extend([
            format!(
                "<< /Type /Font /Subtype /Type0 /BaseFont /{tag}+Sans /Encoding /Identity-H \
                 /DescendantFonts [{cid_font} 0 R] >>"
            )
            .into_bytes(),
            format!(
                "<< /Type /Font /Subtype /CIDFontType2 /BaseFont /{tag}+Sans /CIDSystemInfo \
                 << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> \
                 /CIDToGIDMap /Identity /DW 600 /FontDescriptor {descriptor} 0 R >>"
            )
            .into_bytes(),
            format!(
                "<< /Type /FontDescriptor /FontName /{tag}+Sans /Flags 4 \
                 /FontBBox [0 -200 1000 800] /ItalicAngle 0 /Ascent 800 /Descent -200 \
                 /CapHeight 700 /StemV 80 /FontFile2 {stream} 0 R >>"
            )
            .into_bytes(),
            raw_stream(&format!("/Length1 {}", program.len()), &program),
        ]);
    }
    let program = type1_support::program(
        &[
            (".notdef", type1_support::rect(500, 0, 0, 10, 10)),
            ("A", type1_support::rect(700, 50, 0, 600, 710)),
            ("B", type1_support::rect(650, 60, -20, 510, 680)),
            ("C", type1_support::rect(600, 40, 0, 500, 500)),
        ],
        &[],
        &[(65, "A"), (66, "B"), (67, "C")],
    );
    objects.extend([
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Boxes /FirstChar 65 /LastChar 67 \
          /Widths [700 650 600] /FontDescriptor 14 0 R >>"
            .to_vec(),
        b"<< /Type /FontDescriptor /FontName /Boxes /Flags 4 /FontBBox [0 -20 700 710] \
          /ItalicAngle 0 /Ascent 710 /Descent -20 /CapHeight 700 /StemV 80 /FontFile 15 0 R >>"
            .to_vec(),
        type1_support::font_file(&program),
    ]);
    let image = |side: u32, keys: &str, data: &[u8]| {
        let size = format!("/Type /XObject /Subtype /Image /Width {side} /Height {side}");
        raw_stream(&format!("{size} {keys}"), data)
    };
    let places = |side: u32| (0..side).flat_map(move |y| (0..side).map(move |x| (x, y)));
    let seen: Vec<u8> = places(SIDE)
        .flat_map(|(x, y)| [4 * x, 4 * y, (x * y) % 251].map(|level| level as u8))
        .collect();
    let mask: Vec<u8> = places(SIDE).map(|(x, y)| (2 * (x + y)) as u8).collect();
    // Three shapes of eight samples a side, one of them in each cell of twelve.
    let shapes = [
        [0x3C, 0x42, 0x81, 0x81, 0x81, 0x81, 0x42, 0x3C],
        [0xFF, 0x81, 0x81, 0xFF, 0x80, 0x80, 0x80, 0x80],
        [0x18, 0x18, 0x18, 0xFF, 0xFF, 0x18, 0x18, 0x18],
    ];
    let mut bits = vec![0xFF; (SHAPES / 8 * SHAPES) as usize];
    for (x, y) in places(SHAPES) {
        let (column, row) = (x % 12, y % 12);
        let shape: [u8; 8] = shapes[((x / 12 + 2 * (y / 12)) % 3) as usize];
        if column < 8 && row < 8 && shape[row as usize] & (0x80 >> column) != 0 {
            bits[(y * SHAPES / 8 + x / 8) as usize] &= !(0x80 >> (x % 8));
        }
    }
    objects.extend([
        image(
            SIDE,
            "/BitsPerComponent 8 /ColorSpace /DeviceRGB /SMask 17 0 R",
            &seen,
        ),
        image(SIDE, "/BitsPerComponent 8 /ColorSpace /DeviceGray", &mask),
        image(SHAPES, "/BitsPerComponent 1 /ColorSpace /DeviceGray", &bits),
    ]);
    let input = raw_pdf(&objects);

    let document = Document::open(input.clone()).expect("it opens");
    let saved = save(&mut document.editor(), &Preset::Screen.options());
    let content = saved.content.report().expect("content is minified");
    assert_eq!((content.minified.len(), content.kept.len()), (1, 0));
    let fonts = saved.fonts.report().expect("the programs are cut");
    let count = (fonts.subsetted.len(), fonts.joined.len());
    assert_eq!(count, (2, 1), "{fonts:?}");
    assert_eq!((&*fonts.untouched, &*fonts.apart), (&[][..], &[][..]));
    assert_eq!(fonts.unconverted, [], "a Type 1 program becomes a CFF");
    let images = saved.images.report().expect("images are coded again");
    let recoded: Vec<_> = images
        .recoded
        .iter()
        .map(|one| (one.image.num, one.resized, one.coding))
        .collect();
    let expected = [
        (16, (16, 16), ImageCoding::Flate),
        (17, (16, 16), ImageCoding::Flate),
        (18, (SHAPES, SHAPES), ImageCoding::Jbig2Symbols),
    ];
    assert_eq!(recoded, expected, "{images:?}");

    written_support::rewritten("an optimised document", &input, saved.bytes.clone());
    let hash = sha(&saved.bytes);
    assert_eq!(
        hash, OPTIMISED_DOCUMENT,
        "the optimised document is not the bytes it was. If two targets disagree, \
         this is a determinism bug; if what a preset writes changed on purpose, \
         read the document first, then paste:\n\n\
         const OPTIMISED_DOCUMENT: &str = \"{hash}\";\n"
    );
}

/// What `each_object_stream_policy_is_the_same_bytes_on_every_target` hashes: the file saved
/// by each of the policies, one after another, recorded from the first target it runs on,
/// which prints the line to paste, and held on every other.
const OBJECT_STREAM_POLICIES: &str =
    "ce76aca610fbcbf9565d023912557228f519376c3e3d203d490fa791a27d83fa";

/// **Each object-stream policy is the same bytes on every target** (SU-08.1), by the SHA-256
/// of the files that one document is saved in: with no object stream, with every object that
/// can be in one packed anew, with each in the stream that it came in, and with the others
/// packed beside those. The document has two such streams, their numbers among those of its
/// objects and their objects in an order of their own. Before it hashes, it holds each file to
/// where its policy has every object, so one that does something else fails rather than
/// becoming the pin.
#[test]
fn each_object_stream_policy_is_the_same_bytes_on_every_target() {
    use std::collections::BTreeMap;
    use tinker_pdf::{Object, WriteOptions, XrefEntry};

    // The objects in each of the streams of `document`, by the stream's number, and how many
    // that are no stream lie by themselves.
    let placed = |document: &Document| {
        let mut streams: BTreeMap<u32, Vec<(u32, u32)>> = BTreeMap::new();
        let mut loose = 0;
        for (num, entry) in document.cos().xref().iter() {
            match entry {
                XrefEntry::InStream { stream_num, idx } => {
                    streams.entry(stream_num).or_default().push((idx, num));
                }
                XrefEntry::Offset { gen, .. } => {
                    let object = document.cos().get(tinker_pdf::ObjRef::new(num, gen));
                    let object = object.expect("it is there");
                    loose += usize::from(!matches!(*object, Object::Stream(_)));
                }
                XrefEntry::Free { .. } => {}
            }
        }
        let in_order = |mut objects: Vec<(u32, u32)>| {
            objects.sort_unstable();
            objects
                .into_iter()
                .map(|(_, num)| num)
                .collect::<Vec<u32>>()
        };
        let streams = streams
            .into_iter()
            .map(|(num, objects)| (num, in_order(objects)));
        (streams.collect::<Vec<_>>(), loose)
    };
    let input = packed_support::packed();
    let document = Document::open(input.clone()).expect("it opens");
    let came = [(5, vec![7, 1, 2]), (6, vec![10, 8])];
    assert_eq!(placed(&document), (came.to_vec(), 2));

    let mut all = Vec::new();
    for (object_streams, keep_object_streams, expected) in [
        (false, false, (Vec::new(), 7)),
        (true, false, (vec![(11, vec![1, 2, 3, 7, 8, 9, 10])], 0)),
        (false, true, (came.to_vec(), 2)),
        (true, true, ([&came[..], &[(11, vec![3, 9])]].concat(), 0)),
    ] {
        let saved = document.editor().save(&WriteOptions {
            object_streams,
            keep_object_streams,
            ..WriteOptions::default()
        });
        let after = written_support::rewritten("a file of objects packed", &input, saved.clone());
        let how = format!("packed: {object_streams}, kept: {keep_object_streams}");
        assert_eq!(placed(&after), expected, "{how}");
        let text = after.page(0).expect("a page").text().plain_text();
        assert_eq!(text.trim_end(), "packed and kept", "{how}");
        all.extend_from_slice(&saved);
    }
    let hash = sha(&all);
    assert_eq!(
        hash, OBJECT_STREAM_POLICIES,
        "the files are not the bytes they were. If two targets disagree, this is a \
         determinism bug; if how a file is written changed on purpose, read it first, \
         then paste:\n\n\
         const OBJECT_STREAM_POLICIES: &str = \"{hash}\";\n"
    );
}

/// What `each_write_switch_is_the_same_bytes_on_every_target` hashes: the files that two
/// documents are saved in by each of the switches, one after another, recorded from the
/// first target it runs on, which prints the line to paste, and held on every other.
const WRITE_SWITCHES: &str = "ed114ec7db689a4afb8e7d2a48e5e5790a611e69d646edd5f38253ac539df1b3";

/// **Each switch of what a file says of itself alone is the same bytes on every target**
/// (SU-08.2), by the SHA-256 of the files that two documents are saved in: known by what they
/// say, which is the default, and by the one identifier for tests, their streams ending on a
/// line before `endstream` and on that of it. Before it hashes, it holds both documents to the
/// constant under that identifier, and to strings of their own without it that are the same
/// in every save.
#[test]
fn each_write_switch_is_the_same_bytes_on_every_target() {
    use tinker_pdf::{FileIdentifier, Name, ObjRef, WriteOptions};

    let mut builder = DocumentBuilder::new();
    builder.add_page(100.0, 100.0, |page| {
        page.fill_rect(10.0, 10.0, 50.0, 50.0, 0.3)
    });
    let square = built("a filled square", builder);
    let documents = [packed_support::packed(), square];

    let mut all = Vec::new();
    for (identifier, newline_before_endstream) in [
        (FileIdentifier::Revised, true),
        (FileIdentifier::Static, true),
        (FileIdentifier::Revised, false),
        (FileIdentifier::Static, false),
    ] {
        let how = format!("{identifier:?}, a line for it: {newline_before_endstream}");
        let options = WriteOptions {
            identifier,
            newline_before_endstream,
            ..WriteOptions::default()
        };
        let known_by = documents.each_ref().map(|input| {
            let save = || {
                let document = Document::open(input.clone()).expect("it opens");
                document.editor().save(&options)
            };
            let saved = save();
            assert!(save() == saved, "{how}: once more");
            let after = written_support::rewritten(&how, input, saved.clone());
            let cos = after.cos();
            let numbered = cos
                .xref()
                .iter()
                .filter_map(|(num, _)| cos.get(ObjRef::new(num, 0)).ok());
            let on_its_own_line: Vec<bool> = numbered
                .filter_map(|object| {
                    let end = object.as_stream()?.data_range().end;
                    let end = usize::try_from(end).expect("in the file");
                    Some(saved[end..].starts_with(b"\nendstream"))
                })
                .collect();
            let is_as_asked = |line: &bool| *line == newline_before_endstream;
            assert!(!on_its_own_line.is_empty(), "{how}");
            assert!(on_its_own_line.iter().all(is_as_asked), "{how}");
            all.extend_from_slice(&saved);
            let strings = cos.trailer().get_array(Name::ID).expect("two strings");
            let strings = strings.iter().filter_map(|string| string.as_string());
            strings
                .map(|string| string.bytes.clone())
                .collect::<Vec<_>>()
        });
        let [one, other] = known_by;
        if identifier == FileIdentifier::Static {
            let constant = FileIdentifier::STATIC.to_vec();
            assert_eq!(constant, b"tinker-pdf/fixed");
            assert_eq!(one, [constant.clone(), constant], "{how}");
            assert_eq!(other, one, "{how}");
        } else {
            assert_ne!(one[1], other[1], "{how}");
        }
    }
    let hash = sha(&all);
    assert_eq!(
        hash, WRITE_SWITCHES,
        "the files are not the bytes they were. If two targets disagree, this is a \
         determinism bug; if how a file is written changed on purpose, read it first, \
         then paste:\n\n\
         const WRITE_SWITCHES: &str = \"{hash}\";\n"
    );
}

/// What `the_normalised_form_is_the_same_bytes_on_every_target` hashes: the normalised form of
/// a file of odd values and of one whose objects lie in object streams, one after the other,
/// recorded from the first target it runs on, which prints the line to paste, and held on
/// every other.
const NORMALISED_FORMS: &str = "eccb148f0945d02f8b614e7d4094a86c1b4a6e74ecd525ee64186dd6175b2590";

/// **The normalised form of a file is the same bytes on every target** (SU-03.1), by the SHA-256
/// of that of two files made by hand. The first has reals that no fifteen digits say, whose
/// digits are looked for by reading them, so that it holds how a real is read and written on
/// each target to one answer. Before it hashes, it holds each to be its own normalised form.
#[test]
fn the_normalised_form_is_the_same_bytes_on_every_target() {
    use tinker_pdf::WriteOptions;

    let mut all = Vec::new();
    for (name, input) in [
        ("odd values", odd_support::odd()),
        ("objects in streams", packed_support::packed()),
    ] {
        let saved = |document: &Document| document.editor().save(&WriteOptions::normalised());
        let form = saved(&Document::open(input.clone()).expect("it opens"));
        let read = written_support::rewritten(name, input, form.clone());
        let again = String::from_utf8_lossy(&saved(&read)).into_owned();
        // But for the one object that was at another generation, once.
        let once = String::from_utf8_lossy(&form).replace("% was 9 3\n", "% was 9 0\n");
        assert_eq!(again, once, "{name}");
        all.extend_from_slice(&form);
    }
    let hash = sha(&all);
    assert_eq!(
        hash, NORMALISED_FORMS,
        "the files are not the bytes they were. If two targets disagree, this is a \
         determinism bug; if how a file is written changed on purpose, read it first, \
         then paste:\n\n\
         const NORMALISED_FORMS: &str = \"{hash}\";\n"
    );
}

/// What [`every_type_of_field_is_the_same_on_every_target`] hashes.
const FIELD_TYPES: &str = "22291be9185c6338e7646ee6d5639d91c246ac0e462939869f95f4b0ed13fb22";

/// AN-14.4: a page with a field of every type there is (12.7.4), each named from a prefix,
/// laid out by the editor in Helvetica's widths, whose file is hashed, and drawn with a
/// synthetic face standing in for it, whose pixels are.
#[test]
fn every_type_of_field_is_the_same_on_every_target() {
    use tinker_pdf::field_flags::{
        COMB, FILE_SELECT, MULTILINE, MULTI_SELECT, PASSWORD, RICH_TEXT,
    };
    use tinker_pdf::{
        ButtonFace, CaptionPlace, ChoiceOption, Dict, FieldBorder, FieldBorderStyle, FieldLook,
        FormXObject, NewField, NewFieldKind, PixelFormat, RadioButton, Rect, WriteOptions,
    };

    let mut builder = DocumentBuilder::new();
    builder.add_page(300.0, 260.0, |_| {});
    let blank = written_support::authored("an empty page", builder.finish());
    let mut editor = blank.editor();
    let icon = FormXObject {
        bbox: [0.0, 0.0, 10.0, 10.0],
        matrix: None,
        group: None,
        content: b"1 0 0 rg\n0 0 m 10 0 l 5 10 l f\n",
    };
    let icon = editor.add_form(&icon, Dict::new()).expect("a form");

    // Two columns of six places, and the two halves of one.
    let place = |at: usize| {
        let (x, y) = (10 + 145 * (at % 2), 212 - 40 * (at / 2));
        let (x, y) = (x as f64, y as f64);
        Rect {
            x0: x,
            y0: y,
            x1: x + 135.0,
            y1: y + 36.0,
        }
    };
    let half = |at: usize, right: bool| {
        let Rect { x0, x1, .. } = place(at);
        let middle = (x0 + x1) / 2.0;
        let (x0, x1) = if right { (middle, x1) } else { (x0, middle) };
        Rect {
            x0,
            x1,
            ..place(at)
        }
    };
    let text = |at: usize, value: &str, max_len: Option<u32>| NewFieldKind::Text {
        page: 0,
        rect: place(at),
        value: Some(value.to_owned()),
        max_len,
    };
    let options = || {
        let option = |(text, export): (&str, &str)| ChoiceOption::new(text).exported_as(export);
        [("Ada", "A"), ("Grace", "G"), ("Katherine", "K")]
            .map(option)
            .to_vec()
    };
    let button = |export: &str, right: bool| RadioButton {
        export: export.to_owned(),
        page: 0,
        rect: half(7, right),
    };
    let several = "A line, and another that is longer than its box is wide\nThe last";
    let fields = [
        ("Text", text(0, "Ada Lovelace", None), 0),
        ("Text", text(1, several, None), MULTILINE),
        ("Text", text(2, "A9/71", Some(9)), COMB),
        ("Text", text(3, "secret", None), PASSWORD),
        ("Text", text(4, "reports/a.pdf", None), FILE_SELECT),
        ("Text", text(5, "Rich & plain", None), RICH_TEXT),
        (
            "Button",
            NewFieldKind::Checkbox {
                page: 0,
                rect: place(6),
                export: "Yes".to_owned(),
                checked: true,
            },
            0,
        ),
        (
            "Button",
            NewFieldKind::Radio {
                buttons: vec![button("left", false), button("right", true)],
                selected: Some("right".to_owned()),
            },
            0,
        ),
        (
            "Button",
            NewFieldKind::PushButton {
                page: 0,
                rect: place(8),
                face: ButtonFace::Both {
                    caption: "Send it".to_owned(),
                    icon,
                    place: CaptionPlace::Right,
                },
            },
            0,
        ),
        (
            "Choice",
            NewFieldKind::ListBox {
                page: 0,
                rect: place(9),
                options: options(),
                selected: vec![0, 2],
                top: 0,
            },
            MULTI_SELECT,
        ),
        (
            "Choice",
            NewFieldKind::ComboBox {
                page: 0,
                rect: place(10),
                options: options(),
                editable: false,
                value: Some("G".to_owned()),
            },
            0,
        ),
        (
            "Signature",
            NewFieldKind::Signature {
                page: 0,
                rect: place(11),
            },
            0,
        ),
    ];
    let borders = [
        FieldBorderStyle::Solid,
        FieldBorderStyle::Dashed(vec![4.0, 2.0]),
        FieldBorderStyle::Beveled,
        FieldBorderStyle::Inset,
        FieldBorderStyle::Underline,
    ];
    for (at, (prefix, kind, flags)) in fields.into_iter().enumerate() {
        let name = editor.unique_field_name(prefix).expect("a name");
        let mut field = NewField::new(name, kind);
        field.flags = flags;
        // Half of them at the size their boxes have room for.
        field.font_size = if at % 2 == 0 { 0.0 } else { 9.5 };
        field.look = FieldLook {
            background: Some(vec![0.95, 0.95, 0.8]),
            border: Some(FieldBorder {
                colour: vec![0.2, 0.4, 0.2],
                width: 1.5,
                style: borders[at % borders.len()].clone(),
            }),
            text: vec![0.1, 0.1, 0.6],
            ..FieldLook::default()
        };
        editor.add_field(&field).expect("a field is made");
    }

    let mut hashed = editor.save(&WriteOptions::default());
    let document = written_support::authored("a page of fields", &hashed);
    let mut names: Vec<String> = document
        .form_fields()
        .into_iter()
        .map(|is| is.name)
        .collect();
    names.sort();
    assert_eq!(
        names.join(" "),
        "Button1 Button2 Button3 Choice1 Choice2 Signature1 Text1 Text2 Text3 Text4 Text5 Text6"
    );
    let document = document.with_fonts(book_face());
    let bitmap = document.page(0).expect("a page").render(&RenderOptions {
        scale: 1.5,
        ..RenderOptions::default()
    });
    // Each of them shows something in the colour of its text, but the one that is to be signed.
    assert_eq!(bitmap.format, PixelFormat::Rgb8);
    let is_text = |pixel: &[u8]| pixel[2] > 120 && pixel[0] < 90 && pixel[1] < 90;
    for at in 0..12 {
        let Rect { x0, y0, x1, y1 } = place(at);
        let [left, right] = [x0, x1].map(|x| (x * 1.5) as usize * 3);
        let [top, foot] = [y1, y0].map(|y| ((260.0 - y) * 1.5) as usize);
        let mut rows = bitmap.data.chunks(bitmap.stride).take(foot).skip(top);
        let shows = rows.any(|row| row[left..right].chunks(3).any(is_text));
        assert_eq!(shows, at != 11, "field {at}");
    }
    hashed.extend_from_slice(&bitmap.width.to_be_bytes());
    hashed.extend_from_slice(&bitmap.height.to_be_bytes());
    hashed.extend_from_slice(&bitmap.data);

    let hash = sha(&hashed);
    assert_eq!(
        hash, FIELD_TYPES,
        "the page of fields is not what it was. If two targets disagree, this is a \
         determinism bug; if how a field is made, laid out, written or drawn changed on \
         purpose, look at the page first, then paste:\n\n\
         const FIELD_TYPES: &str = \"{hash}\";\n"
    );
}

/// What [`a_rich_text_is_drawn_the_same_on_every_target`] hashes.
const RICH_TEXT: &str = "6f78a8a8fe1ae9742345e372625e984804346dc741424b637367c6911f89381f";

/// A page whose document has a form with one font, `/Se`, Liberation Serif whole.
fn page_of_a_form_with_a_font() -> Vec<u8> {
    use render_support::{raw_pdf, raw_stream};

    let face = include_bytes!("../../tinker-pdf-font/data/liberation/LiberationSerif-Regular.ttf");
    let program = tinker_pdf_font::Sfnt::parse(face).expect("a face");
    let units = f64::from(program.units_per_em);
    let widths = (' '..='~').map(|c| {
        let glyph = program.glyph_for_char(c).expect("a glyph");
        let advance = program.advance(glyph).expect("its advance");
        (f64::from(advance) * 1000.0 / units).round().to_string()
    });
    let font = format!(
        "<< /Type /Font /Subtype /TrueType /BaseFont /LiberationSerif /FirstChar 32 \
         /LastChar 126 /Widths [{}] /Encoding /WinAnsiEncoding /FontDescriptor \
         << /Type /FontDescriptor /FontName /LiberationSerif /FontFamily (Liberation Serif) \
         /Flags 34 /FontBBox [-543 -303 1277 981] /ItalicAngle 0 /Ascent 891 /Descent -216 \
         /CapHeight 656 /StemV 80 /FontFile2 5 0 R >> >>",
        widths.collect::<Vec<_>>().join(" ")
    );
    raw_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [] \
          /DR << /Font << /Se 4 0 R >> >> >> >>"
            .to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 240 120] /Resources << >> >>".to_vec(),
        font.into_bytes(),
        raw_stream(&format!("/Length1 {}", face.len()), face),
    ])
}

/// **A rich text is drawn the same on every target** (AN-16.2b): a text box whose text is as
/// large as all of it fits, in the font that its form has, justified and at the right, a run
/// of it raised, one underlined in another colour and a paragraph seen through; and a line
/// whose caption is in lines of its own (AN-16.2c), at a slope. What it holds is the size that
/// the lines' lengths choose, the lines themselves, where a caption's are, and how the page
/// they are set on becomes the look; the file is hashed, and its pixels. Before it hashes, it
/// holds that the size is one that was chosen, and that each look is read as its text is.
#[cfg(feature = "html")]
#[test]
fn a_rich_text_is_drawn_the_same_on_every_target() {
    use tinker_pdf::{annotate, Annotation, AnnotationPayload, RichText, WarningKind};

    let input = page_of_a_form_with_a_font();
    let document = Document::open(input.clone()).expect("it opens");
    let mut editor = document.editor();
    let place = (20.0, 20.0, 220.0, 100.0);
    let mut text_box = Annotation::free_text(place, "Owed", "/Se 0 Tf 0.1 0.1 0.5 rg");
    text_box.rich_text = Some(RichText::Text(
        "<body xmlns=\"http://www.w3.org/1999/xhtml\"><p style=\"text-align:justify\">Of what was \
         <span style=\"color:#A02020;text-decoration:underline\">owed</span> nothing is left to be \
         paid by either of the two that signed for it, or by those who come after them, and no \
         word is said of the rest.</p><p style=\"text-align:right;font-size:150%\">Paid 120\
         <span style=\"vertical-align:4pt;font-size:60%\">2</span></p>\
         <p style=\"opacity:0.4\">AVAST, for To and We.</p></body>"
            .to_owned(),
    ));
    if let AnnotationPayload::FreeText { default_style, .. } = &mut text_box.payload {
        *default_style = Some("line-height:1.1".to_owned());
    }
    annotate::add(&mut editor, 0, &text_box).expect("it is added");
    let mut line = Annotation::line((20.0, 105.0), (220.0, 115.0));
    line.contents = Some("From To to We".to_owned());
    line.rich_text = Some(RichText::Text(
        "<body xmlns=\"http://www.w3.org/1999/xhtml\" style=\"font:7pt 'Liberation Serif'\">\
         <p>From <span style=\"color:#A02020;font-size:9pt\">To</span> to We</p>\
         <p>12 AVAST</p></body>"
            .to_owned(),
    ));
    if let AnnotationPayload::Line { caption, .. } = &mut line.payload {
        *caption = true;
    }
    annotate::add(&mut editor, 0, &line).expect("it is added");
    let warnings = document.warnings();
    let faults = warnings.iter();
    let mut faults = faults.filter(|warning| matches!(warning.kind, WarningKind::RichText(_)));
    assert_eq!(faults.next(), None);

    let saved = editor.save(&tinker_pdf::WriteOptions::default());
    let made = written_support::rewritten("a page with a rich text on it", &input, &saved);
    let page = made.page(0).expect("the page");
    let read = page.annotation_text(0).expect("it is drawn");
    let text = read.plain_text().replace('\n', " ");
    for said in ["Of what was owed nothing", "Paid 1202", "for To and We."] {
        assert!(text.contains(said), "{text:?}");
    }
    let letters = read.lines().into_iter().flat_map(|line| &line.chars);
    let sizes = letters.map(|c| c.size);
    let sizes: Vec<f64> = sizes.collect();
    let (least, most) = (
        sizes.iter().copied().fold(f64::MAX, f64::min),
        sizes.iter().copied().fold(0.0, f64::max),
    );
    assert!(4.0 < least && most < 18.0, "{least} to {most}");
    let caption = page.annotation_text(1).expect("it is drawn");
    assert_eq!(caption.plain_text().trim_end(), "From To to We\n12 AVAST");

    let bitmap = page.render(&RenderOptions {
        scale: 2.0,
        ..RenderOptions::default()
    });
    assert_eq!((bitmap.width, bitmap.height), (480, 240));
    let mut hashed = saved;
    hashed.extend_from_slice(&bitmap.width.to_be_bytes());
    hashed.extend_from_slice(&bitmap.height.to_be_bytes());
    hashed.extend_from_slice(&bitmap.data);

    let hash = sha(&hashed);
    assert_eq!(
        hash, RICH_TEXT,
        "a rich text is not drawn as it was. If two targets disagree, this is a determinism \
         bug; if how one is laid out, made to fit or taken into a look changed on purpose, \
         look at the page first, then paste:\n\n\
         const RICH_TEXT: &str = \"{hash}\";\n"
    );
}

/// What [`rich_fields_are_drawn_the_same_on_every_target`] hashes.
const RICH_FIELDS: &str = "e84e54a4bb54a69fb2e20c38d60d0004d5a87882a4d71ae4be235dce8968e8f4";

/// **Fields of rich text are drawn the same on every target** (AN-16.3): one of several lines
/// in a bevelled box, as large as all of it fits, and one that is a line across its box, both
/// in the font that their form has. What it holds is the size of each, which the lengths of
/// its lines choose, where the one line is, and how the page that each is set on becomes the
/// look of its widget; the file is hashed, and its pixels. Before it hashes, it holds that
/// both are read as they are written, and that both are smaller than a field's text is that
/// has room.
#[cfg(feature = "html")]
#[test]
fn rich_fields_are_drawn_the_same_on_every_target() {
    use tinker_pdf::field_flags::{MULTILINE, RICH_TEXT};
    use tinker_pdf::{
        FieldBorder, FieldBorderStyle, NewField, NewFieldKind, Object, PdfString, Rect, WarningKind,
    };

    let input = page_of_a_form_with_a_font();
    let document = Document::open(input.clone()).expect("it opens");
    let mut editor = document.editor();
    let body = "<body xmlns=\"http://www.w3.org/1999/xhtml\">";
    for (name, (y0, y1), flags, value, rich) in [
        (
            "Terms",
            (44.0, 110.0),
            RICH_TEXT | MULTILINE,
            "Paid in full on the day it is owed, or\nAVAST: nothing is owed at all.",
            "<p style=\"text-align:justify\">Paid <span style=\"color:#A02020\">in full</span> on \
             the day that it is owed, and not a day later than the one that the two of them have \
             agreed upon in what is written over their names, or</p>\
             <p style=\"text-align:right\">AVAST: <u>nothing</u> is owed at all.</p>",
        ),
        (
            "Reference",
            (10.0, 34.0),
            RICH_TEXT,
            "To We 120, of Wayward and Vavasour, for the whole of it",
            "<p>To <span style=\"font-size:150%\">We</span> 12<span \
             style=\"vertical-align:3pt;font-size:60%\">0</span>, of <u>Wayward</u> and Vavasour, \
             for the whole of it</p><p>and no more</p>",
        ),
    ] {
        let kind = NewFieldKind::Text {
            page: 0,
            rect: Rect {
                x0: 20.0,
                y0,
                x1: 220.0,
                y1,
            },
            value: None,
            max_len: None,
        };
        let mut field = NewField::new(name, kind);
        field.flags = flags;
        field.look.border = Some(FieldBorder {
            colour: vec![0.2, 0.4, 0.2],
            width: 1.0,
            style: FieldBorderStyle::Beveled,
        });
        let field = editor.add_field(&field).expect("a field is made");
        // In the form's own font, at no size, where one is made in Helvetica.
        let dict = editor.get(field).and_then(|field| field.as_dict().cloned());
        let mut dict = dict.expect("the field");
        for (key, said) in [
            (&b"DA"[..], "/Se 0 Tf 0.1 0.1 0.5 rg"),
            (b"DS", "font-family:'Liberation Serif'"),
        ] {
            let said = Object::String(PdfString::literal(said.as_bytes().to_vec()));
            dict.insert(editor.intern(key), said);
        }
        editor.put(field, Object::Dict(dict));
        let rich = format!("{body}{rich}</body>");
        assert_eq!(editor.fill_rich_text(name, value, &rich), Ok(Vec::new()));
    }
    let warnings = document.warnings();
    let faults = warnings.iter();
    let mut faults = faults.filter(|warning| matches!(warning.kind, WarningKind::RichText(_)));
    assert_eq!(faults.next(), None);

    let saved = editor.save(&tinker_pdf::WriteOptions::default());
    let made = written_support::rewritten("a page with fields of rich text", &input, &saved);
    let page = made.page(0).expect("the page");
    for (at, said) in [
        (
            0,
            ["Paid in full on the day", "AVAST: nothing is owed at all."],
        ),
        (1, ["To We 120, of Wayward and", "for the whole of it"]),
    ] {
        let read = page.annotation_text(at).expect("it is drawn");
        let text = read.plain_text().replace('\n', " ");
        assert!(said.iter().all(|said| text.contains(said)), "{text:?}");
        assert!(!text.contains("no more"), "{text:?}");
        let letters = read.lines().into_iter().flat_map(|line| &line.chars);
        let least = letters.map(|c| c.size).fold(f64::MAX, f64::min);
        assert!(4.0 < least && least < 11.0, "{least}");
    }

    let bitmap = page.render(&RenderOptions {
        scale: 2.0,
        ..RenderOptions::default()
    });
    assert_eq!((bitmap.width, bitmap.height), (480, 240));
    let mut hashed = saved;
    hashed.extend_from_slice(&bitmap.width.to_be_bytes());
    hashed.extend_from_slice(&bitmap.height.to_be_bytes());
    hashed.extend_from_slice(&bitmap.data);

    let hash = sha(&hashed);
    assert_eq!(
        hash, RICH_FIELDS,
        "fields of rich text are not drawn as they were. If two targets disagree, this is a \
         determinism bug; if how one is laid out, made to fit or taken into a look changed on \
         purpose, look at the page first, then paste:\n\n\
         const RICH_FIELDS: &str = \"{hash}\";\n"
    );
}

// ---- spell checking (AN-26) ---------------------------------------------------------

/// What [`spell_checking_is_the_same_on_every_target`] hashes: what is asked of a dictionary of
/// a form, and what is misspelled in it.
const SPELLING: &str = "9300ab666f202ea756d16baaa299adb4e0691039eb619ebae6e86724f0452811";

/// **The same words are misspelled on every target** (AN-26.1): the values of a form that are in
/// many scripts, in small letters and in capitals, joined and cut short, each word that is asked
/// for in the order that it is, with its language, and where those are that a dictionary does not
/// know which knows a third of them. What it holds is where the words of a text are, and which other
/// spellings of one there are.
#[test]
fn spell_checking_is_the_same_on_every_target() {
    use tinker_pdf::{spelling, NewField, NewFieldKind, Rect};

    let values = [
        "The Quick brown FOX, e.g. a red-brown one, can\u{2019}t jump; it's 3rd in line.",
        "\u{1B}de\u{1B}Die STRASSE ist gro\u{DF}, \u{1B}frCA\u{1B}l\u{2019}\u{E9}cole d\u{E9}j\u{E0} vu",
        "\u{39F} \u{39F}\u{394}\u{39F}\u{3A3} \u{3B5}\u{3AF}\u{3BD}\u{3B1}\u{3B9} \u{39C}\u{3B1}\u{3BA}\u{3C1}\u{3CD}\u{3C2}.",
        "\u{41F}\u{420}\u{418}\u{412}\u{415}\u{422}, \u{41C}\u{43E}\u{441}\u{43A}\u{432}\u{430} \u{438} co\u{AD}op",
        "\u{645}\u{6CC}\u{200C}\u{62E}\u{648}\u{627}\u{647}\u{645} \u{5E6}\u{5D4}\u{5F4}\u{5DC} \u{5D2}\u{5F3}\u{5D9}\u{5E8}\u{5E4}\u{5D4}",
        "\u{915}\u{94D}\u{937}\u{924}\u{94D}\u{930}\u{93F}\u{92F} \u{CA8}\u{CAE}\u{CB8}\u{CCD}\u{C95}\u{CBE}\u{CB0}",
        "\u{D55C}\u{AD6D}\u{C5B4} \u{B9D0}, \u{65E5}\u{672C}\u{8A9E}\u{306E} text \u{E44}\u{E17}\u{E22} end.End_of",
        "\u{1C5}amija \u{130}stanbul \u{FB01}nal a\u{308}ber na\u{308}her www.example.invalid x@y.z",
    ];
    let mut builder = DocumentBuilder::new();
    builder.add_page(300.0, 300.0, |_| {});
    let blank = written_support::authored("a page for a form", builder.finish());
    let mut editor = blank.editor();
    for (number, value) in values.into_iter().enumerate() {
        let y = 10.0 + 30.0 * number as f64;
        let field = NewFieldKind::Text {
            page: 0,
            rect: Rect {
                x0: 10.0,
                y0: y,
                x1: 290.0,
                y1: y + 20.0,
            },
            value: Some(value.to_owned()),
            max_len: None,
        };
        let field = editor.add_field(&NewField::new(format!("field {number}"), field));
        field.expect("the field is made");
    }

    let said = std::cell::RefCell::new(String::new());
    let third = |word: &str, language: Option<&str>| {
        let known = word.chars().map(u32::from).sum::<u32>() % 3 == 0;
        let line = format!("{word:?} {language:?} {known}\n");
        said.borrow_mut().push_str(&line);
        known
    };
    let spelling = spelling::over(&editor, &third);
    let mut said = said.into_inner();
    assert_eq!(
        spelling.texts.len(),
        values.len(),
        "each has a word that is not known: {said}"
    );
    for text in &spelling.texts {
        said.push_str(&format!("{:?} {:?}\n", text.place, text.words));
    }

    let hash = sha(said.as_bytes());
    assert_eq!(
        hash, SPELLING,
        "the words of a form are not what they were. If two targets disagree, this is a \
         determinism bug; if where a word ends or how it may be spelled changed on purpose, read \
         what is asked for first, then paste:\n\n\
         const SPELLING: &str = \"{hash}\";\n\n{said}"
    );
}

/// What [`a_detected_form_is_stable_across_targets`] hashes.
const DETECTED_FORM: &str = "9f46da484632d66164d6cbc3c6cc9c69e31283970b8c573aa9e27a25f4caa5a6";

/// AN-25.5: the places of a flat form of each sort that has any, one down the page, one from
/// the right and one from the left, each turned and drawn in another way: what each is, to the
/// last bit of its rectangle, with its label and its name, and the file whose fields they are
/// made.
#[test]
fn a_detected_form_is_stable_across_targets() {
    use flat_form_support::{form, Construction, Script, Sort};
    use tinker_pdf::form_detect::create_fields;
    use tinker_pdf::WriteOptions;

    let forms = [
        (
            Sort::BoxesAndCombs,
            Construction::FourFills,
            Script::DownThePage,
        ),
        (
            Sort::LinesAndSquares,
            Construction::Rounded,
            Script::RightToLeft,
        ),
        (Sort::Grids, Construction::Ground, Script::LeftToRight),
    ];
    let mut hashed = Vec::new();
    for (at, (sort, construction, script)) in forms.into_iter().enumerate() {
        let form = form(sort, construction, at + 1, script, at);
        let of_form = form.name();
        let flat = Document::open(form.bytes.clone()).expect("the form opens");
        let places = flat.page(0).expect("a page").detected_fields().fields;
        assert_eq!(places.len(), form.places.len(), "{of_form}");
        for place in &places {
            let said = (place.kind, place.rotation, &place.label, &place.name);
            hashed.extend_from_slice(format!("{said:?}\n").as_bytes());
            let (x0, y0, x1, y1) = place.rect;
            for edge in [x0, y0, x1, y1] {
                hashed.extend_from_slice(&edge.to_bits().to_be_bytes());
            }
        }
        let mut editor = flat.editor();
        let made = create_fields(&mut editor, 0, &places).expect("a field of each place");
        assert_eq!(made.len(), places.len(), "{of_form}");
        let saved = editor.save(&WriteOptions::default());
        let filled = written_support::rewritten(&of_form, &form.bytes, &saved);
        assert!(filled.form_fields().len() >= places.len(), "{of_form}");
        hashed.extend_from_slice(&saved);
    }

    let hash = sha(&hashed);
    assert_eq!(
        hash, DETECTED_FORM,
        "the places of the flat forms are not what they were. If two targets disagree, this \
         is a determinism bug; if what is found, how it is named or what is made of it changed \
         on purpose, hold it to the floor first (tests/form_detection.rs), then paste:\n\n\
         const DETECTED_FORM: &str = \"{hash}\";\n"
    );
}

// ---- a layout made in code (ED-44) ------------------------------------------------

/// What `a_layout_made_in_code_is_the_same_on_every_target` hashes: the document and
/// the pixels of its first chapter, recorded from the first target it runs on, which
/// prints the line to paste, and held on every other.
const LAYOUT_MADE_IN_CODE: &str =
    "6d2504058b7e8470d1a4bb56b346b9c5883dd1806e4aac06e2df1aa96584a314";

/// **A layout made in code is the same bytes and the same pixels on every target**
/// (ED-44.8): the report of twenty pages that the benchmark set lays out, in two embedded
/// faces, with a picture that floats, justified text whose words are broken at soft
/// hyphens, lists, columns with a rule between them, and a table over pages in each
/// chapter, its header and its footer on each of them. Before it hashes, it holds that the
/// report is the document its markup is, to the byte, and that a table is read once.
#[cfg(feature = "html")]
#[test]
fn a_layout_made_in_code_is_the_same_on_every_target() {
    let files = made::Files {
        regular: include_bytes!(
            "../../tinker-pdf-font/data/liberation/LiberationSerif-Regular.ttf"
        )
        .to_vec(),
        bold: include_bytes!("../../tinker-pdf-font/data/liberation/LiberationSerif-Bold.ttf")
            .to_vec(),
        seal: include_bytes!("epub/source/figures/plate-a.png").to_vec(),
    };
    let (width, height) = OpenOptions::default().page;
    let page = tinker_pdf::PageBox::new(width, height);
    let (bytes, report) = made::written(&files, page);
    assert_eq!(report.warnings(), []);
    assert_eq!(report.pages(), made::PAGES);
    let (markup, _) = made::from_markup(&files, page);
    assert!(bytes == markup, "it is not the document that its markup is");

    let document = written_support::authored("the report made in code", bytes.clone());
    let pages = made::PAGES / 5;
    let text: Vec<String> = (0..)
        .take(pages)
        .map(|index| document.page(index).expect("a page").text().plain_text())
        .collect();
    let read = |what: &str| {
        text.iter()
            .map(|page| page.matches(what).count())
            .sum::<usize>()
    };
    assert_eq!(
        (read("Depot 1"), read("December"), read("Depot 2")),
        (1, 1, 0)
    );

    let mut hashed = bytes;
    for index in (0..).take(pages) {
        let bitmap = document
            .page(index)
            .expect("a page")
            .render(&RenderOptions::default());
        assert_eq!((bitmap.width, bitmap.height), (432, 648));
        hashed.extend_from_slice(&bitmap.data);
    }
    let hash = sha(&hashed);
    assert_eq!(
        hash, LAYOUT_MADE_IN_CODE,
        "the layout made in code is not what it was. If two targets disagree, this is a \
         determinism bug; if how it is laid out, written or drawn changed on purpose, read \
         the pages first, then paste:\n\n\
         const LAYOUT_MADE_IN_CODE: &str = \"{hash}\";\n"
    );
}

/// What `redacted_glyphs_are_the_same_bytes_on_every_target` hashes: the saved file, recorded
/// from the first target it runs on, which prints the line to paste, and held on every other.
const REDACTED_GLYPHS: &str = "de2918b6b1c385ecba5db9dfcbbce6c49ff29e54c1d54a113fc207464630e1ce";

/// **A page whose Type 3 glyphs were redacted is the same bytes on every target** (ED-35.4),
/// by the SHA-256 of the file it is saved in: glyphs that say words by text of their own, by
/// a form, by a mask and by a pattern, each shown under a rectangle and beside it, and one
/// that is shown under it alone. Before it hashes, it holds the page to what went and what is
/// drawn yet, so one that says its words fails rather than becoming the pin.
#[test]
fn redacted_glyphs_are_the_same_bytes_on_every_target() {
    use render_support::{raw_pdf, raw_stream};
    use tinker_pdf::redact::{self, Redaction};
    use tinker_pdf::WriteOptions;

    let word = |size: f64| format!("BT /F0 {size} Tf .3 Tc (BAC) Tj ET");
    let content = "BT .2 .4 .7 rg /T3 10.5 Tf 1 0 0 1 20 150 Tm (abcde) Tj \
        .98 .1 -.1 .98 20 60 Tm (abcd) Tj ET";
    let form = |entries: &str, content: &str| {
        raw_stream(
            &format!(
                "/Type /XObject /Subtype /Form /BBox [0 0 100 100] \
                 /Resources << /Font << /F0 5 0 R >> >> {entries}"
            ),
            content.as_bytes(),
        )
    };
    let glyphs = [
        format!("100 0 d0 {}", word(30.5)),
        "100 0 d0 .5 0 0 .5 0 10 cm /Fm Do".to_owned(),
        "100 0 d0 /Masked gs 0 0 90 90 re f".to_owned(),
        "100 0 d0 /Pattern cs /Words scn 5 5 80 60 re f".to_owned(),
        format!("100 0 d0 {}", word(20.0)),
    ];
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 4 0 R \
          /Resources << /Font << /T3 8 0 R >> >> >>"
            .to_vec(),
        raw_stream("", content.as_bytes()),
    ];
    objects.extend(render_support::curvy_font_objects());
    objects.push(
        b"<< /Type /Font /Subtype /Type3 /FontBBox [0 0 100 100] /FontMatrix [.01 0 0 .01 0 0] \
          /CharProcs << /a 9 0 R /b 10 0 R /c 11 0 R /d 12 0 R /e 13 0 R >> \
          /Encoding << /Differences [97 /a /b /c /d /e] >> /FirstChar 97 /LastChar 101 \
          /Widths [100 100 100 100 100] /Resources << /Font << /F0 5 0 R >> \
          /XObject << /Fm 14 0 R >> /Pattern << /Words 16 0 R >> \
          /ExtGState << /Masked << /SMask << /S /Luminosity /G 15 0 R >> >> >> >> >>"
            .to_vec(),
    );
    objects.extend(glyphs.iter().map(|glyph| raw_stream("", glyph.as_bytes())));
    objects.extend([
        form("", &format!("{} 0 -5 90 4 re f", word(44.25))),
        form(
            "/Group << /S /Transparency /CS /DeviceGray >>",
            &format!(".9 g {}", word(40.0)),
        ),
        raw_stream(
            "/Type /Pattern /PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 40 20] \
             /XStep 40 /YStep 20 /Matrix [.1 0 0 .1 0 0] /Resources << /Font << /F0 5 0 R >> >>",
            word(15.75).as_bytes(),
        ),
    ]);
    let input = raw_pdf(&objects);
    let document = Document::open(input.clone()).expect("it opens");
    let mut editor = document.editor();
    let area = tinker_pdf_cos::Rect {
        x0: 10.0,
        y0: 145.0,
        x1: 190.0,
        y1: 165.0,
    };
    let areas = [Redaction { area, mark: true }];
    let report = redact::apply(&mut editor, 0, &areas).expect("the page is there");
    assert_eq!((report.glyphs, report.warnings.len()), (5, 0), "{report:?}");
    let saved = editor.save(&WriteOptions::default());
    let handed = written_support::Handed::from(saved.clone()).with_copies(editor.copies());
    let after = written_support::rewritten("a page of redacted glyphs", &input, handed);
    let numbers = 1..=after.cos().max_object_number();
    for stream in numbers.map(|number| tinker_pdf::ObjRef::new(number, 0)) {
        let said = after.cos().stream_decoded(stream).unwrap_or_default();
        let is_in = said.windows(5).any(|bytes| bytes == b"(BAC)");
        assert!(!is_in, "{stream:?} says it");
    }
    let drawn = after
        .page(0)
        .expect("a page")
        .render(&RenderOptions::default());
    assert!(ink(&drawn) > 3000, "{} pixels are drawn", ink(&drawn));

    let hash = sha(&saved);
    assert_eq!(
        hash, REDACTED_GLYPHS,
        "the redacted glyphs are not the bytes they were. If two targets disagree, this is \
         a determinism bug; if what a redaction writes changed on purpose, read the content \
         first, then paste:\n\n\
         const REDACTED_GLYPHS: &str = \"{hash}\";\n"
    );
}

/// What `a_scrubbed_document_is_the_same_bytes_on_every_target` hashes: the saved file, recorded
/// from the first target it runs on, which prints the line to paste, and held on every other.
const SCRUBBED_DOCUMENT: &str = "fc0150aa111e5d08d72ac0a91730417116cea4787db699fdc5a666c7a7fc3298";

/// **A document that said elsewhere what was redacted is the same bytes on every target**
/// (ED-36e.5), by the SHA-256 of the file it is saved in: two words go off the one page that
/// shows them, and out of the property list of that and of something beside it, a structure
/// element, the page's private data, a note, a link, a field, an outline title, the name of a
/// destination, an attached file, the information and the label of the page. Before it hashes,
/// it holds the file to say neither, so one that does fails rather than becoming the pin.
#[test]
fn a_scrubbed_document_is_the_same_bytes_on_every_target() {
    use render_support::{raw_pdf, raw_stream};
    use tinker_pdf::redact::{self, Redaction, Scrubbed};
    use tinker_pdf::WriteOptions;

    let content = "/P << /MCID 0 /ActualText (Zoe Quill) >> BDC BT /F0 12.5 Tf 20 150 Td \
        (Zoe Quill) Tj ET EMC /Span << /ActualText (Quill at the harbour) >> BDC \
        BT /F0 12.5 Tf 20 60 Td (Harbour) Tj ET EMC";
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R /MarkInfo << /Marked true >> /StructTreeRoot 8 0 R \
          /AcroForm << /Fields [12 0 R] /DA (/F0 9 Tf) /DR << /Font << /F0 5 0 R >> >> >> \
          /Names << /Dests << /Names [(bay) [3 0 R /Fit] (zoe quill) [3 0 R /XYZ 0 170 0]] >> \
          /EmbeddedFiles << /Names [(a.txt) 15 0 R (b.txt) 17 0 R] >> >> /Outlines 13 0 R \
          /PageLabels << /Nums [0 << /P (Quill ) /S /D >>] >> >>"
            .to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 4 0 R /StructParents 0 \
          /Resources << /Font << /F0 5 0 R >> >> /LastModified (D:20260101000000Z) \
          /PieceInfo << /App << /LastModified (D:20260101000000Z) /Private (Quill) >> >> \
          /Annots [10 0 R 11 0 R 12 0 R 19 0 R] >>"
            .to_vec(),
        raw_stream("", content.as_bytes()),
    ];
    objects.extend(render_support::curvy_font_objects());
    let others = [
        "<< /Type /StructTreeRoot /K 9 0 R /ParentTree << /Nums [0 [9 0 R]] >> >>",
        "<< /Type /StructElem /S /P /P 8 0 R /Pg 3 0 R /ActualText (Zoe Quill) /K 0 >>",
        "<< /Type /Annot /Subtype /Text /Rect [150 20 168 38] /Contents (Of Quill, at dawn) >>",
        "<< /Type /Annot /Subtype /Link /Rect [20 145 90 165] /Border [0 0 0] /Dest (bay) >>",
        "<< /Type /Annot /Subtype /Widget /FT /Tx /T (whom) /V (Zoe) /Rect [120 80 180 95] \
         /DA (/F0 9 Tf) >>",
        "<< /Type /Outlines /First 14 0 R /Last 14 0 R /Count 1 >>",
        "<< /Title (Quill at the harbour) /Parent 13 0 R /Dest (zoe quill) >>",
    ];
    objects.extend(others.map(|object| object.as_bytes().to_vec()));
    for (name, says) in [("a.txt", "A letter to Zoe Quill."), ("b.txt", "Tides.")] {
        let stream = objects.len() + 2;
        objects.push(
            format!("<< /Type /Filespec /F ({name}) /UF ({name}) /EF << /F {stream} 0 R >> >>")
                .into_bytes(),
        );
        objects.push(raw_stream("/Type /EmbeddedFile", says.as_bytes()));
    }
    objects.push(
        b"<< /Type /Annot /Subtype /Link /Rect [20 20 90 40] /Border [0 0 0] /Dest (zoe quill) >>"
            .to_vec(),
    );
    let input = raw_pdf(&objects);
    let mut editor = Document::open(input.clone()).expect("it opens").editor();
    let _ = editor.set_title("What Quill said");
    let area = tinker_pdf_cos::Rect {
        x0: 10.0,
        y0: 145.0,
        x1: 190.0,
        y1: 165.0,
    };
    let report = redact::apply(&mut editor, 0, &[Redaction { area, mark: true }]);
    let report = report.expect("the page is there");
    let scrubbed = Scrubbed {
        marks: 2,
        elements: 1,
        private_data: 1,
        annotations: 1,
        annotation_text: 1,
        field_values: 1,
        outline: 1,
        destinations: 3,
        attachments: 1,
        metadata: 1,
        other_text: 1,
    };
    assert_eq!(report.scrubbed, scrubbed);
    assert_eq!((report.glyphs, report.warnings.len()), (9, 0), "{report:?}");
    let saved = editor.save(&WriteOptions::default());
    let handed = written_support::Handed::from(saved.clone()).with_copies(editor.copies());
    let after = written_support::rewritten("a scrubbed document", &input, handed);
    for number in 1..=after.cos().max_object_number() {
        let stream = tinker_pdf::ObjRef::new(number, 0);
        let said = after.cos().stream_decoded(stream).unwrap_or_default();
        for bytes in [&saved, &said] {
            let text = String::from_utf8_lossy(bytes).to_lowercase();
            assert!(
                !text.contains("quill") && !text.contains("zoe"),
                "{stream:?}"
            );
        }
    }
    assert_eq!(after.attachments().len(), 1, "the tides");

    let hash = sha(&saved);
    assert_eq!(
        hash, SCRUBBED_DOCUMENT,
        "the scrubbed document is not the bytes it was. If two targets disagree, this is \
         a determinism bug; if what a redaction writes changed on purpose, read the file \
         first, then paste:\n\n\
         const SCRUBBED_DOCUMENT: &str = \"{hash}\";\n"
    );
}

/// What `a_flattened_page_is_the_same_bytes_on_every_target` hashes: the saved file, recorded
/// from the first target it runs on, which prints the line to paste, and held on every other.
const FLATTENED_PAGE: &str = "500adc9c1d0862b8a1267ec37701b00bfb511e0fdd1c9ce762f32b9518b118b3";

/// **A page that is left as one image is the same bytes on every target** (ED-36c.2), by the
/// SHA-256 of the file it is saved in: a page that is turned and has text, a slanted stroke, a
/// shape that is half seen through and a note, with a word redacted, drawn at a resolution that
/// puts nothing on a whole pixel. Before it hashes, it holds the page to be one image and to
/// look as the redacted page does, so one that does not fails rather than becoming the pin.
#[test]
fn a_flattened_page_is_the_same_bytes_on_every_target() {
    use render_support::{raw_pdf, raw_stream};
    use tinker_pdf::redact::{self, Redaction};
    use tinker_pdf::WriteOptions;

    const DPI: f64 = 100.3;
    let content = "0.9 g 10 10 180 130 re f 0.8 0.1 0.2 RG 3 w 20 20 m 150 90 l S \
        /Half gs 0.1 0.5 0.3 rg 60 40 m 120 45 130 100 70 110 c h f \
        BT 0 g /F0 15.5 Tf 25 145 Td (secret) Tj ET BT /F0 12.5 Tf 25 25 Td (harbour) Tj ET";
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 170] /Rotate 90 /Contents 4 0 R \
          /Resources << /Font << /F0 5 0 R >> /ExtGState << /Half << /ca 0.5 >> >> >> \
          /Annots [8 0 R] >>"
            .to_vec(),
        raw_stream("", content.as_bytes()),
    ];
    objects.extend(render_support::curvy_font_objects());
    objects.push(
        b"<< /Type /Annot /Subtype /Square /Rect [140 110 180 135] /C [0 0 1] /IC [1 1 0] >>"
            .to_vec(),
    );
    let input = raw_pdf(&objects);
    let document = Document::open(input.clone()).expect("it opens");
    let mut editor = document.editor();
    let area = tinker_pdf_cos::Rect {
        x0: 10.0,
        y0: 141.0,
        x1: 190.0,
        y1: 165.0,
    };
    let report = redact::apply(&mut editor, 0, &[Redaction { area, mark: true }]);
    assert_eq!(report.map(|report| report.glyphs), Some(6));
    let look = |bytes: Vec<u8>| {
        let document = Document::open(bytes).expect("it opens");
        let page = document.page(0).expect("a page");
        let drawn = page.render(&RenderOptions::at_dpi(DPI));
        (drawn.width, drawn.height, drawn.data)
    };
    let redacted = look(editor.save(&WriteOptions::default()));
    let done = redact::flatten_to_image(&document, &mut editor, &[0], DPI).expect("it is drawn");
    let [page] = done.as_slice() else {
        panic!("one page: {done:?}");
    };
    assert_eq!(
        (page.width, page.height, page.warnings.len()),
        (237, 279, 0)
    );
    let saved = editor.save(&WriteOptions::default());
    let handed = written_support::Handed::from(saved.clone()).with_copies(editor.copies());
    let after = written_support::rewritten("a flattened page", &input, handed);
    let page = after.page(0).expect("a page");
    assert_eq!((page.images().len(), page.annotations().len()), (1, 0));
    assert_eq!(page.text().plain_text(), "");
    assert!(
        look(saved.clone()) == redacted,
        "it looks as the redacted page does"
    );

    let hash = sha(&saved);
    assert_eq!(
        hash, FLATTENED_PAGE,
        "the flattened page is not the bytes it was. If two targets disagree, this is a \
         determinism bug; if what a render draws or a redaction writes changed on purpose, \
         look at the page first, then paste:\n\n\
         const FLATTENED_PAGE: &str = \"{hash}\";\n"
    );
}
