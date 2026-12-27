//! Never-panic under hostile input, enforced on every `cargo test`.
//!
//! The fuzz targets in `fuzz/` cover the same entry points far more deeply,
//! but they need a nightly toolchain and `cargo-fuzz`, so nobody runs them by
//! accident. This runs on stable, in CI, on every commit, and it is what
//! stops ruling 1 from being enforced by review alone.
//!
//! The inputs are the real fixtures put through deterministic damage —
//! truncation, byte flips, chunk deletion, and structural word corruption
//! aimed at the things a PDF parser trusts. Every mutation is derived from a
//! fixed seed (ruling 4), so a failure names the exact input that caused it
//! and reproduces on any machine.
//!
//! What is asserted is only that nothing panics and nothing hangs. A mutated
//! file that opens is not required to be *right* — half of them are nonsense,
//! and reporting nonsense calmly is the whole point of the leniency ladder.

#![cfg_attr(
    not(feature = "full"),
    allow(
        dead_code,
        unused_imports,
        unused_variables,
        reason = "a build that leaves some of the parts out runs the tests of the others"
    )
)]

use std::mem::size_of;
use std::path::PathBuf;
use std::sync::Arc;

use tinker_pdf::form_data::{
    FdfField, FdfFile, FdfNamedFile, FdfOption, FdfPage, FdfTemplate, FieldData, FormData,
    FormDataWarning, MAX_FORM_DATA_BYTES,
};
use tinker_pdf::media::{MediaContent, Sound};
use tinker_pdf::three_d::scene::Budget;
use tinker_pdf::three_d::ArtworkRendering;
use tinker_pdf::{
    Action, Document, FieldValue, RenderOptions, RenderWarning, ShreddedSource, SliceSource,
};

/// The run `fuzz/fuzz_targets/content_text.rs` makes of an input.
#[path = "../../../fuzz/src/content_text.rs"]
mod content_text;
#[cfg(feature = "markdown")]
mod export_support;
/// What `fuzz/fuzz_targets/form_data.rs` asks of the annotations of a file.
#[path = "../../../fuzz/src/form_annotations.rs"]
mod form_annotations;
#[path = "../../../fuzz/src/form_data.rs"]
mod form_data;
mod written_support;
use written_support::{authored, synthesised};

/// A hand-rolled xorshift, so the corpus is identical everywhere.
///
/// A random-number crate would be a dependency for the sake of one function,
/// and a seeded one from the standard library does not exist.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn below(&mut self, bound: usize) -> usize {
        if bound == 0 {
            return 0;
        }
        (self.next() % bound as u64) as usize
    }
}

/// How many inputs to sweep.
///
/// The same work costs eighty times more without optimisation, so a debug
/// `cargo test` takes a representative slice and a release run — which is
/// what CI does — takes the whole sweep. Scaling the corpus rather than
/// skipping the test keeps it honest in both.
fn sweep(full: usize) -> usize {
    if cfg!(debug_assertions) {
        (full / 20).max(8)
    } else {
        full
    }
}

fn fixtures() -> Vec<(String, Vec<u8>)> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("testdata");

    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().is_some_and(|e| e == "pdf") {
            if let Ok(bytes) = std::fs::read(&path) {
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                out.push((name, bytes));
            }
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

/// One deterministic mutation of a file.
fn mutate(original: &[u8], rng: &mut Rng) -> Vec<u8> {
    let mut bytes = original.to_vec();
    if bytes.is_empty() {
        return bytes;
    }

    match rng.next() % 6 {
        0 => {
            // Truncation, which is what a half-finished download looks like
            // and what the repair scanner exists for.
            let keep = rng.below(bytes.len());
            bytes.truncate(keep);
        }
        1 => {
            // A handful of byte flips.
            for _ in 0..1 + rng.below(16) {
                let at = rng.below(bytes.len());
                bytes[at] ^= 1 << rng.below(8);
            }
        }
        2 => {
            // A chunk removed from the middle, which shifts every offset
            // after it and makes the cross-reference table lie.
            let start = rng.below(bytes.len());
            let end = (start + 1 + rng.below(256)).min(bytes.len());
            bytes.drain(start..end);
        }
        3 => {
            // The structural keywords a parser trusts, damaged in place.
            for needle in [
                b"xref".as_slice(),
                b"trailer",
                b"startxref",
                b"stream",
                b"endobj",
                b"/Length",
                b"/Root",
            ] {
                if let Some(at) = find(&bytes, needle) {
                    let offset = at + rng.below(needle.len());
                    bytes[offset] = b'?';
                }
            }
        }
        4 => {
            // A number replaced with something absurd: lengths and offsets
            // are where a trusting parser allocates or indexes wrongly.
            if let Some(at) = find(&bytes, b"/Length") {
                let replacement = b" 999999999999 ";
                let end = (at + 7 + replacement.len()).min(bytes.len());
                bytes.splice(at + 7..end, replacement.iter().copied());
            }
        }
        _ => {
            // Random bytes spliced in, which is the least structured damage
            // and the most likely to reach an unexpected branch.
            let at = rng.below(bytes.len());
            let junk: Vec<u8> = (0..1 + rng.below(64)).map(|_| rng.next() as u8).collect();
            bytes.splice(at..at, junk);
        }
    }

    bytes
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

/// Whether `latex`, a formula's, holds what a file draws as text alone: every
/// group opened in it closes, nothing ends the formula before it does, and no
/// character is there that the format takes for an error, a comment, a
/// parameter or a shift out of mathematics.
fn is_contained(latex: &str) -> bool {
    let inside = [("\\(", "\\)"), ("\\[", "\\]")]
        .iter()
        .find_map(|(open, close)| latex.strip_prefix(open)?.strip_suffix(close));
    let Some(inside) = inside else {
        return false;
    };
    let mut open = 0_usize;
    let mut chars = inside.chars();
    while let Some(c) = chars.next() {
        match c {
            // The name of a command, or a character written by one.
            '\\' => {
                if matches!(chars.next(), None | Some('(' | ')' | '[' | ']')) {
                    return false;
                }
            }
            '{' => open += 1,
            '}' if open > 0 => open -= 1,
            '}' | '$' | '%' | '#' => return false,
            c if c.is_control() => return false,
            _ => {}
        }
    }
    open == 0
}

/// Reads the formulas of `page`, the ones its structure tree states and then all
/// of them by where its glyphs and bars stand, and holds what is written of each:
/// markup that nests no deeper than it says it does, and LaTeX in which no
/// character of the file's is one of the language's. How many were read.
fn hold_formulas(page: &tinker_pdf::Page) -> usize {
    let mut read = 0;
    for hide_structure in [false, true] {
        for zone in page.math(&tinker_pdf::MathOptions { hide_structure }) {
            let (markup, latex) = (zone.mathml(), zone.latex());
            assert_eq!(markup.is_some(), latex.is_some());
            let (Some(markup), Some(latex)) = (markup, latex) else {
                continue;
            };
            assert!(tinker_pdf::math::canonical(&markup).is_some(), "{markup:?}");
            assert!(is_contained(&latex), "{latex:?}");
            read += 1;
        }
    }
    read
}

/// The document's first page exported, as its structure tree states it and as what it
/// draws has it: whatever the file nests, names and spells, the Markdown is read back as
/// what the export says, and the chunks say that whole.
fn hold_exports(doc: &Document) {
    for hide_structure in [false, true] {
        let export = doc.export(&tinker_pdf::ExportOptions {
            pages: Some(0..1),
            inference: tinker_pdf::InferenceOptions { hide_structure },
        });
        #[cfg(feature = "markdown")]
        {
            export_support::reads_back(&export);
            export_support::cut_well(&export, 60);
        }
    }
}

/// The document as semantic HTML, where it is tagged: whatever the file nests, names and
/// says, a browser's parser finds nothing wrong with it, and nothing in it that runs.
fn hold_accessible_html(doc: &Document) {
    let mut options = tinker_pdf::AccessibleHtmlOptions::default();
    (options.figure_dpi, options.max_picture_bytes) = (36.0, 1 << 16);
    let Ok(html) = doc.accessible_html(&options) else {
        return;
    };
    let read = tinker_pdf_xml::html::parse(&html.markup, &tinker_pdf_xml::Limits::DEFAULT);
    assert_eq!(read.errors(), 0, "{}", html.markup);
    for element in read.nodes().iter().filter_map(|node| node.element()) {
        let is_run = matches!(
            &*element.name,
            "script" | "iframe" | "object" | "embed" | "link"
        );
        assert!(!is_run, "<{}>", element.name);
        for own in &element.attributes {
            assert!(
                !own.name.starts_with("on"),
                "{} of <{}>",
                own.name,
                element.name
            );
        }
    }
}

/// Everything a caller can reach, run over one input.
///
/// A document that opens and then panics on use is no better than one that
/// panics on open, so this exercises the whole surface rather than stopping
/// at `open`.
/// The least that a file can say it is of ISO 19005, for a screen.
fn archival() -> tinker_pdf::ArchivalProfile {
    tinker_pdf::ArchivalProfile {
        part: tinker_pdf::ArchivalPart::Two,
        level: Some(tinker_pdf::ArchivalLevel::B),
        destination_profile: tinker_pdf::SRGB_PROFILE.to_vec(),
        destination_space: tinker_pdf::DeviceSpace::Rgb,
        output_condition: "sRGB IEC 61966-2-1".to_string(),
        language: None,
    }
}

fn exercise(bytes: Vec<u8>) {
    let Ok(doc) = Document::open(bytes) else {
        return;
    };
    // What `open` synthesised from bytes that are not a PDF is this engine's
    // own writing, and hostile input must never make it write a file the
    // validator refuses. A mutated PDF is only read, and is not held.
    let doc = if doc.archive().is_some() {
        synthesised("a document synthesised from hostile input", doc)
    } else {
        doc
    };

    let _ = doc.ladder_level();
    let _ = doc.warnings();
    // Every object, for the first that is read otherwise than it is written; and
    // the file read again by its objects alone, whatever its tables say of them.
    let _ = doc.first_repair();
    let _ = doc.repaired();
    // Ruling 13's validator reads the cross-reference sections out of the
    // bytes itself, which is a second parser over hostile input and belongs
    // here for exactly that reason.
    let _ = doc.validate();
    // The PDF/A rule engine walks every object in the cross-reference table,
    // follows the nesting inside each one, and pull-parses whatever the
    // metadata stream turned out to hold. Three parsers over hostile input,
    // and the design doc puts the call here for that reason. Each rule group
    // is asked for on its own as well as together, because a group that only
    // ever ran beside another has never been shown to survive alone.
    let _ = doc.validate_pdfa();
    let _ = doc.validate_pdfa_with(tinker_pdf::PdfACoverage::SYNTAX);
    let _ = doc.validate_pdfa_with(tinker_pdf::PdfACoverage::METADATA);
    // PDF/UA's validator reads the same packet through its own identification
    // reader and walks the structure tree and the fonts again, so it is a
    // second set of readers over the same hostile bytes (docs/design/pdfua.md
    // puts the call here).
    let _ = doc.validate_pdfua();
    let _ = doc.validate_pdfua_with(tinker_pdf::PdfUaCoverage::STRUCTURE);
    // PDF/X's reads `/Info`, the page tree's boxes and every annotation's
    // rectangle on its own (docs/design/pdfx.md puts the call here). A
    // hostile file rarely claims a PDF/X level, so the rules behind the
    // claim run here only when it does; `pdfx_rules.rs` holds them.
    let _ = doc.validate_pdfx();
    let _ = doc.validate_pdfx_with(tinker_pdf::PdfXCoverage::SYNTAX);
    // And the save that hands over a PDF/A or says why not, which reads the
    // whole document for what its profile has another word on, writes it and
    // reads that again: whatever the file is, one that it writes was judged to
    // its end and nothing is found against it.
    let options = tinker_pdf::write::SaveOptions::default();
    let saved = tinker_pdf::write::save_archival(&mut doc.editor(), &options, &archival());
    if let Ok(saved) = saved {
        let written = Document::open(saved.bytes).expect("what it writes opens");
        let verdict = written.validate_pdfa();
        assert!(verdict.found_nothing(), "{verdict:?}");
    }
    // Where the bytes of the file go, which walks it from its first byte to its
    // last and parses what looks like an object wherever one stands: whatever is
    // in it, each byte is counted once.
    let audit = tinker_pdf::space_audit::audit(&doc, 3);
    let counted: u64 = audit.uses.iter().map(|taken| taken.bytes).sum();
    assert_eq!(counted, audit.length);
    // All of it as JSON: every object and every entry of its cross-reference,
    // which `MAX_JSON_MULTIPLE` holds to the length of the file.
    let _ = tinker_pdf::json_form::to_json(&doc);
    let _ = doc.metadata();
    let _ = doc.pdf_version();
    let _ = doc.page_count();
    let _ = doc.outline();
    let _ = doc.article_threads();
    let _ = doc.page_labels();
    let _ = doc.viewer_preferences();
    let _ = doc.form_fields();
    // ISO 32000-2's catalog listings: arrays the file sizes, entries it may
    // share, strings each entry copies within its listing's budget.
    let _ = doc.associated_files();
    let _ = doc.output_intents();
    // What the document has, by category: every reader above, and each action,
    // file and output intent of its catalog, outline, pages, annotations, fields
    // and structure, under budgets that the whole of it shares.
    let _ = doc.feature_report();
    // 14.7: `/K` is a graph with no promise of acyclicity and `/RoleMap` is a
    // rewriting system the file writes for itself, so the structure walk is
    // one of the few readers here whose *input shape* is chosen by the
    // attacker rather than merely corrupted by them.
    let structure = doc.structure();
    if let Some(tree) = &structure {
        let _ = tree.element_count();
        let _ = tree.content_count();
        let _ = tree.object_count();
        let _ = tree.elements().len();
        // `/A` is read per element now (14.7.6.1): an attribute object or an
        // array of them, dictionaries or streams, with values the file chose.
        let _ = tree.element_by_id(b"x");
    }
    // The same graph held to what 14.7 asks of a tree, and the cells of its tables
    // laid out by the rows and columns that the file says they span.
    let _ = tinker_pdf::structure::check(&doc);
    // The signature reader indexes the raw file buffer with offsets the
    // document supplies, which is the shape ruling 1 exists for. Digesting
    // each one exercises the span arithmetic as well as the parse.
    for signature in doc.signatures() {
        let _ = signature.digest(&doc, tinker_pdf::DigestAlgorithm::Sha256);
        let _ = signature.digest(&doc, tinker_pdf::DigestAlgorithm::Sha1);
        let _ = signature.covers_whole_file();
        let _ = signature.validation_key();
    }
    // What each turns out to prove, which reads the CMS that the file has for it.
    let _ = doc.verify_signatures(&tinker_pdf::TrustAnchors::new(), None);
    // The renditions that the document has by name, as deep in one another as the
    // file has them.
    for named in doc.renditions() {
        let _ = named.rendition.choose(&mut |_| true);
    }
    // The security store's arrays and `/VRI` are shaped by the file.
    if let Some(store) = doc.security_store() {
        let _ = store.entries.len();
        let _ = store.warnings.len();
    }
    let _ = doc.permissions();
    let _ = doc.is_encrypted();
    let _ = doc.auth_level();
    // Both the right password and a wrong one, because the failure paths in a
    // security handler are the ones an attacker controls.
    let _ = doc.authenticate("");
    let _ = doc.authenticate("open-sesame");
    let _ = doc.authenticate("\u{0}\u{FFFD}");
    hold_exports(&doc);
    hold_accessible_html(&doc);

    for index in 0..doc.page_count().min(4) {
        let Some(page) = doc.page(index) else {
            continue;
        };
        let _ = page.size();
        let _ = page.media_box();
        let _ = page.crop_box();
        let _ = page.bleed_box();
        let _ = page.trim_box();
        let _ = page.art_box();
        let _ = page.rotation();
        // A page's own `/AF` and (PDF 2.0) `/OutputIntents`.
        let _ = page.associated_files();
        let _ = page.output_intents();
        // 12.9: the page's viewports and the measure each names, and what an
        // annotation says of its own.
        let _ = page.viewports();
        let _ = page.viewport_at(1.0, 1.0);
        for annotation in page.annotations() {
            let _ = annotation.reference.and_then(|r| doc.measured(r));
        }
        // 13.2: what the page's annotations have for a host to play, each by itself
        // too, and the renditions that their actions name, with the medium of each that
        // a host is to play that can play them all; and 13.3's sounds, decoded.
        let play = |sound: Option<Sound>| {
            let decoded = sound.map(|sound| (sound.samples(&doc), sound.wave(&doc)));
            // As many as a small file does not have.
            let samples = decoded.and_then(|(samples, _)| samples.ok());
            let _ = samples.map(|samples| samples.take(1 << 20).last());
        };
        for media in page.media() {
            let _ = media.annotation.and_then(|r| doc.media(r));
            for action in media.annotation.map_or(Vec::new(), |r| doc.actions_of(r)) {
                match action {
                    Action::Rendition(action) => {
                        let rendition = action.rendition.and_then(|of| doc.rendition(&of));
                        let _ = rendition.is_some_and(|of| of.choose(&mut |_| true).is_some());
                    }
                    Action::Sound { sound, .. } => play(sound.and_then(|of| doc.sound(of))),
                    _ => {}
                }
            }
            match media.content {
                MediaContent::Sound(sound) => play(sound),
                MediaContent::RichMedia(rich) => {
                    let _ = (rich.configuration(), rich.view());
                }
                _ => {}
            }
        }
        // 13.6: what the page's 3D annotations show, and their artwork decoded
        // within a budget that a small file does not need.
        for artwork in page.artworks() {
            let _ = artwork.annotation.and_then(|r| doc.artwork(r));
            if let Ok(scene) = artwork.scene(&doc) {
                let _ = scene.placed(&mut Budget::of(1 << 20, 1 << 20));
            }
        }

        let text = page.text();
        let _ = text.plain_text();
        let _ = text.search("e");
        let _ = text.lines();
        let _ = text.blocks().len();
        // UAX #29 over whatever a mutated font decoded to, and the search
        // options, which fold and segment the same text.
        for line in text.lines() {
            let _ = line.words();
        }
        // Selection over whatever geometry a mutated page decoded to: a hit,
        // and corner to corner by character, by word and by line.
        let _ = text.hit((0.0, 0.0));
        for snap in [
            tinker_pdf::Snap::Character,
            tinker_pdf::Snap::Word,
            tinker_pdf::Snap::Line,
        ] {
            let _ = text.select((0.0, 0.0), (1e4, 1e4), snap);
        }
        let _ = text.search_with(
            "e",
            &tinker_pdf::SearchOptions {
                case_sensitive: false,
                whole_word: true,
                diacritic_insensitive: true,
            },
        );
        // And the three serialisations, whose escaping is what a hostile
        // `/ToUnicode` or `/BaseFont` attacks.
        for format in [
            tinker_pdf::TextFormat::Json,
            tinker_pdf::TextFormat::Xml,
            tinker_pdf::TextFormat::Html,
        ] {
            let _ = text.serialize(format, &page.text_frame());
        }

        // The join, over the same `TextPage`. Reached through the tree bound
        // above rather than through `Page::structured_text` so the walk is
        // not repeated per page, which on a mutated file claiming a thousand
        // pages is the difference between a sweep and a timeout.
        if let Some(tree) = &structure {
            let joined = tree.text_for_page(index, &text);
            let _ = joined.plain_text();
            let _ = joined.orphans;
            let _ = joined.unmarked;
        }

        // The inferred reading order: geometry the file chose, read with the
        // tree hidden so the artifacts and the tagged page are both inferred
        // over. On the first page only — the order reads a window of
        // neighbouring pages, and a mutated file may claim a thousand.
        if index == 0 {
            let order = page.inferred_order(&tinker_pdf::InferenceOptions {
                hide_structure: true,
            });
            let _ = order.plain_text();
            let _ = order.moved();
            // The stated tables: a grid placed by spans the file states,
            // which may claim any number of rows and columns.
            for table in page.stated_tables() {
                let _ = (table.rows, table.columns, table.cells.len());
            }
            // And the inferred ones: a lattice of rules the file drew.
            let inferred = page.inferred_tables(&tinker_pdf::TableOptions {
                hide_structure: true,
            });
            let _ = (inferred.tables.len(), inferred.rules.len());
            // The places of a flat form: boxes, lines and squares the file drew.
            let _ = page.detected_fields();
            // And the formulas, stated and inferred.
            hold_formulas(&page);
        }

        // Image extraction describes every image dictionary the page reaches
        // — its space, palette, masks and samples — which the renderer reads
        // only as far as drawing needs.
        let _ = page.images();
        // And hands each back as a file: a codec's input read again, a fax's
        // `/DecodeParms` stated in a TIFF's directory, a JBIG2 stream framed
        // with its globals.
        let _ = page.image_files();
        // And each annotation's appearance read as text, through the
        // preparation its render takes: flags, `/AS`, the fit onto `/Rect`.
        for index in 0..page.annotations().len() {
            let _ = page.annotation_text(index);
        }

        // Deliberately coarse: a mutated file may claim a vast page box, and
        // the interesting failures are in the operators rather than in how
        // many pixels they cover. Rasterizing a full page of every mutation
        // costs minutes and finds nothing the operators do not. Every 3D
        // annotation shows its artwork, whether or not it is to be active.
        let _ = page.render(&RenderOptions {
            scale: 0.05,
            artwork: ArtworkRendering::Always,
            ..RenderOptions::default()
        });
    }
}

#[test]
fn mutated_fixtures_never_panic() {
    let fixtures = fixtures();
    assert!(
        !fixtures.is_empty(),
        "the fixtures are missing, so this test proves nothing"
    );

    for (name, original) in &fixtures {
        // A fixed seed per file, so a failure is reproducible and the case
        // number in the panic message identifies the exact input.
        let mut rng = Rng(0x5DEE_CE66_D1CE_4001 ^ name.len() as u64);
        for case in 0..sweep(400) {
            let mutated = mutate(original, &mut rng);
            // The panic message has to say which case, or reproducing it
            // means running the whole sweep again by hand.
            let label = format!("{name} case {case}");
            let _guard = Guard(&label);
            exercise(mutated);
        }
    }
}

/// Formulas as a typesetter places them: a fraction over a radical, one in the
/// text, a sum between its limits, scripts of scripts and an accent; a matrix
/// between parentheses built of parts, beside a binomial; and the cases after a
/// brace. The letters are in `/I`, an italic, the figures in `/R` and the signs
/// in `/S`, the Symbol face.
const FORMULAS: &str = "\
     BT /I 10 Tf 1 0 0 1 100 200 Tm (x) Tj /S 10 Tf 1 0 0 1 107.22 200 Tm (\") Tj /I 10 \
     Tf 1 0 0 1 116.69 206.77 Tm (a) Tj /R 10 Tf 1 0 0 1 123.91 206.77 Tm (+) Tj /S 10 Tf \
     1 0 0 1 131.77 206.77 Tm ($) Tj /I 10 Tf 1 0 0 1 137.26 206.77 Tm (b) Tj /R 10 Tf 1 \
     0 0 1 124.48 193.14 Tm (2) Tj /I 10 Tf 1 0 0 1 129.48 193.14 Tm (n) Tj /R 10 Tf 1 0 \
     0 1 145.68 200 Tm (+) Tj /R 7 Tf 1 0 0 1 154.74 203.94 Tm (1) Tj /R 7 Tf 1 0 0 1 \
     154.74 196.55 Tm (2) Tj /S 14 Tf 1 0 0 1 161.11 197.99 Tm (#) Tj /I 7 Tf 1 0 0 1 \
     164.35 210.52 Tm (n) Tj /I 7 Tf 1 0 0 1 161.4 190.08 Tm (i) Tj /R 7 Tf 1 0 0 1 \
     163.35 190.08 Tm (=) Tj /R 7 Tf 1 0 0 1 167.3 190.08 Tm (1) Tj /I 10 Tf 1 0 0 1 \
     172.76 200 Tm (x) Tj /I 7 Tf 1 0 0 1 177.2 203.62 Tm (y) Tj /R 5 Tf 1 0 0 1 181.1 \
     206.1 Tm (2) Tj /I 7 Tf 1 0 0 1 177.2 197.2 Tm (j) Tj /S 10 Tf 1 0 0 1 187.42 200 Tm \
     (!) Tj /I 10 Tf 1 0 0 1 197.33 200 Tm (U) Tj /I 10 Tf 1 0 0 1 204.55 200 Tm (y) Tj \
     /R 10 Tf 1 0 0 1 205.36 200 Tm (\\210) Tj /I 10 Tf 1 0 0 1 100 140 Tm (x) Tj /S 10 \
     Tf 1 0 0 1 107.22 140 Tm (\") Tj /S 10 Tf 1 0 0 1 115.49 145.43 Tm (%) Tj /S 10 Tf 1 \
     0 0 1 115.49 133.24 Tm (') Tj /I 10 Tf 1 0 0 1 121.83 146.1 Tm (a) Tj /I 10 Tf 1 0 0 \
     1 139.33 146.1 Tm (b) Tj /R 10 Tf 1 0 0 1 146.55 146.1 Tm (+) Tj /R 10 Tf 1 0 0 1 \
     154.41 146.1 Tm (1) Tj /R 10 Tf 1 0 0 1 119.33 134.1 Tm (12) Tj /I 10 Tf 1 0 0 1 \
     145.9 134.1 Tm (d) Tj /I 7 Tf 1 0 0 1 150.9 132.6 Tm (i) Tj /S 10 Tf 1 0 0 1 159.41 \
     145.43 Tm (\\() Tj /S 10 Tf 1 0 0 1 159.41 133.24 Tm (*) Tj /R 10 Tf 1 0 0 1 165.47 \
     140 Tm (+) Tj /R 28.14 Tf 1 0 0 1 173.33 135.48 Tm (\\() Tj /I 10 Tf 1 0 0 1 182.7 \
     146.77 Tm (n) Tj /I 10 Tf 1 0 0 1 182.98 133.14 Tm (k) Tj /R 28.14 Tf 1 0 0 1 187.7 \
     135.48 Tm (\\)) Tj /I 10 Tf 1 0 0 1 100 80 Tm (f) Tj /S 10 Tf 1 0 0 1 105.56 80 Tm \
     (!) Tj /S 10 Tf 1 0 0 1 115.47 88.35 Tm (-) Tj /S 10 Tf 1 0 0 1 115.47 78.25 Tm (.) \
     Tj /S 10 Tf 1 0 0 1 115.47 68.15 Tm (/) Tj /I 10 Tf 1 0 0 1 120.41 86.82 Tm (x) Tj \
     /I 10 Tf 1 0 0 1 140.34 86.82 Tm (y) Tj /S 10 Tf 1 0 0 1 147.56 86.82 Tm (\") Tj /R \
     10 Tf 1 0 0 1 155.83 86.82 Tm (2) Tj /S 10 Tf 1 0 0 1 120.41 72.42 Tm (,) Tj /I 10 \
     Tf 1 0 0 1 125.9 72.42 Tm (x) Tj /I 10 Tf 1 0 0 1 140.34 72.42 Tm (y) Tj /S 10 Tf 1 \
     0 0 1 147.56 72.42 Tm (!) Tj /I 10 Tf 1 0 0 1 157.47 72.42 Tm (U) Tj ET 116.69 202.3 \
     25.57 0.4 re f 137.26 215.54 5 0.4 re f 154.74 202.3 3.5 0.4 re f";

/// **Formulas whose glyphs and bars are moved, resized, turned and changed**:
/// what reads a formula compares where things stand, so what is hostile to it
/// is a page's numbers, and damage to the file as bytes seldom leaves any to
/// compare. Some of a page's numbers are changed here, and some of its strings
/// for characters that MathML or LaTeX has a use for, and what is read is held
/// as [`hold_formulas`] says.
#[test]
fn mutated_formulas_never_panic() {
    use tinker_pdf::DocumentBuilder;

    const SIGNS: [(&str, u16); 15] = [
        ("element", 713),
        ("lessequal", 549),
        ("summation", 713),
        ("radical", 549),
        ("parenlefttp", 384),
        ("parenleftex", 384),
        ("parenleftbt", 384),
        ("parenrighttp", 384),
        ("parenrightex", 384),
        ("parenrightbt", 384),
        ("alpha", 631),
        ("minus", 549),
        ("bracelefttp", 494),
        ("braceleftmid", 494),
        ("braceleftbt", 494),
    ];
    const TEXTS: [&str; 16] = [
        "(\\()",
        "(\\))",
        "([)",
        "(|)",
        "({)",
        "(})",
        "($)",
        "(%)",
        "(#)",
        "(&)",
        "(\\\\)",
        "(^)",
        "(_)",
        "(lim)",
        "(if)",
        // A bell, a dollar, a percent and a brace, by what the page states.
        "/Span <</ActualText <FEFF000700240025007D>>> BDC (x) Tj EMC ()",
    ];
    let changed = |word: &str, rng: &mut Rng| -> String {
        let Ok(value) = word.parse::<f64>() else {
            return TEXTS[rng.below(TEXTS.len())].to_owned();
        };
        let value = match rng.below(8) {
            0 => 0.0,
            1 => -value,
            2 => value * 1e6,
            3 => value / 7.0,
            _ => value + rng.below(4001) as f64 / 100.0 - 20.0,
        };
        format!("{value}")
    };

    let words: Vec<&str> = FORMULAS.split(' ').collect();
    let changes: Vec<usize> = (0..words.len())
        .filter(|at| words[*at].starts_with('(') || words[*at].parse::<f64>().is_ok())
        .collect();
    let (names, widths): (Vec<&str>, Vec<u16>) = SIGNS.into_iter().unzip();
    let mut rng = Rng(0x4D41_5448_4D4C_4C54);
    let mut read = 0;
    let cases = sweep(4000);
    for case in 0..cases {
        let mut words: Vec<String> = words.iter().map(|word| (*word).to_owned()).collect();
        for _ in 0..rng.below(16) {
            let at = changes[rng.below(changes.len())];
            words[at] = changed(&words[at], &mut rng);
        }
        let content = words.join(" ");
        let label = format!("case {case}: {content}");
        let _guard = Guard(&label);
        let mut builder = DocumentBuilder::new();
        assert!(
            builder.add_base_font(b"R", b"Times-Roman")
                && builder.add_base_font(b"I", b"Times-Italic")
                && builder.add_named_font(b"S", b"Symbol", b'!', &names, &widths)
        );
        builder.add_page(300.0, 300.0, |page| page.raw(content.as_bytes()));
        let document = Document::open(builder.finish()).expect("a file of this engine's opens");
        read += hold_formulas(&document.page(0).expect("a page"));
    }
    assert!(
        read > cases,
        "{read} formulas read over {cases} pages, each of three read twice"
    );
}

/// The `render_page` seeds of 13.6, the one whose views state everything a view can
/// and the one with markups made for a view, mutated: read by every reader, and
/// drawn large enough for its artworks to have pixels, each in place of its normal
/// appearance and each as it is drawn by default.
#[test]
fn mutated_artworks_never_panic() {
    let seeds = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/corpus/render_page");
    let originals = ["artworks.pdf", "artwork-markups.pdf"]
        .map(|name| std::fs::read(seeds.join(name)).expect("the seed is committed"));
    let mut rng = Rng(0x5DEE_CE66_D1CE_4001);
    let mut drawn = 0;
    for case in 0..sweep(400) {
        let mutated = mutate(&originals[case % 2], &mut rng);
        let label = format!("artworks case {case}");
        let _guard = Guard(&label);
        if let Some(page) = Document::open(mutated.clone())
            .ok()
            .and_then(|doc| doc.page(0))
        {
            // A box as large as a mutation can make it is drawn no larger than
            // the page's own is here.
            let scale = 120.0 / page.size().0.max(page.size().1).max(120.0);
            for artwork in [ArtworkRendering::Always, ArtworkRendering::Activated] {
                let bitmap = page.render(&RenderOptions {
                    scale,
                    artwork,
                    ..RenderOptions::default()
                });
                let undrawn = |warning: &RenderWarning| {
                    matches!(warning, RenderWarning::UndrawnArtwork { annotation: 0, .. })
                };
                let is_drawn = !bitmap.warnings.iter().any(undrawn);
                drawn += usize::from(is_drawn && !page.artworks().is_empty());
            }
        }
        exercise(mutated);
    }
    assert!(drawn > 0, "no mutation left an artwork to draw");
}

/// The same document, over a source that answers one byte at a time.
///
/// Ruling 1 binds the streaming path as much as the buffered one, and the
/// streaming path has arithmetic the buffered one does not: window bases,
/// offsets rebased from window to document, chunk boundaries, and a growth
/// loop that must terminate. A hostile file drives all of it.
///
/// Fewer operations than [`exercise`] on purpose. The point here is the read
/// path -- open, page tree, render -- rather than every reader in the facade,
/// which the buffered sweep already covers over the same inputs.
fn exercise_streamed(bytes: Vec<u8>) {
    if bytes.is_empty() {
        return;
    }
    let source = Arc::new(ShreddedSource::new(SliceSource::new(bytes)));
    let Ok(doc) = Document::open_streaming(source) else {
        return;
    };
    let _ = doc.ladder_level();
    let _ = doc.warnings();
    let _ = doc.is_streamed();
    let _ = doc.first_page_end();
    let _ = doc.page_count();
    if let Some(page) = doc.page(0) {
        let _ = page.size();
        let _ = page.render(&RenderOptions {
            scale: 0.25,
            ..RenderOptions::default()
        });
        let _ = page.text();
    }
    let _ = doc.cos().complete_validation();
    let _ = doc.whole_file_fetched();
}

/// The mutated corpus again, streamed.
#[test]
fn mutated_fixtures_never_panic_over_a_shredded_source() {
    let fixtures = fixtures();
    assert!(
        !fixtures.is_empty(),
        "the fixtures are missing, so this test proves nothing"
    );

    for (name, original) in &fixtures {
        // The same seeds as the buffered sweep, so the two see the same
        // inputs and a case number means the same thing in both.
        let mut rng = Rng(0x5DEE_CE66_D1CE_4001 ^ name.len() as u64);
        for case in 0..sweep(120) {
            let mutated = mutate(original, &mut rng);
            let label = format!("{name} case {case} shredded");
            let _guard = Guard(&label);
            exercise_streamed(mutated);
        }
    }
}

/// Names the case in flight, so a panic message points at it.
///
/// The panic itself is what fails the test; this only makes the report
/// actionable, which matters when the input is one of forty thousand.
struct Guard<'a>(&'a str);

impl Drop for Guard<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("hostile_input: panicked on {}", self.0);
        }
    }
}

/// Bytes that are not a PDF at all, which is what a mistyped filename or a
/// content-type mismatch delivers.
#[test]
fn arbitrary_bytes_never_panic() {
    let mut rng = Rng(0x1234_5678_9ABC_DEF0);

    for case in 0..sweep(4000) {
        let length = rng.below(4096);
        let mut bytes: Vec<u8> = (0..length).map(|_| rng.next() as u8).collect();

        // Half of them start with a header, so the parser commits to treating
        // them as a PDF rather than rejecting them at the first byte.
        if case % 2 == 0 {
            bytes.splice(0..0, b"%PDF-1.7\n".iter().copied());
        }

        let _guard = Guard("arbitrary");
        exercise(bytes);
    }
}

/// The shapes that have historically broken PDF parsers, written out rather
/// than stumbled upon: a fuzzer needs a long time to invent a cycle, and
/// these are cheap to state directly.
#[test]
fn known_hostile_shapes_never_panic() {
    let cases: &[(&str, &[u8])] = &[
        ("empty", b""),
        ("header only", b"%PDF-1.7"),
        ("no trailer", b"%PDF-1.7\n1 0 obj\n<< >>\nendobj\n"),
        (
            "a page tree that points at itself",
            b"%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [2 0 R] >>\nendobj\n\
trailer\n<< /Size 3 /Root 1 0 R >>\n%%EOF\n",
        ),
        (
            "a page that is its own parent",
            b"%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 3 0 R /MediaBox [0 0 1 1] >>\nendobj\n\
trailer\n<< /Size 4 /Root 1 0 R >>\n%%EOF\n",
        ),
        (
            "an object that resolves to itself",
            b"%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 1 0 R >>\nendobj\n\
trailer\n<< /Size 2 /Root 1 0 R >>\n%%EOF\n",
        ),
        (
            "a media box of infinities",
            b"%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [-1e400 -1e400 1e400 1e400] >>\nendobj\n\
trailer\n<< /Size 4 /Root 1 0 R >>\n%%EOF\n",
        ),
        (
            "a content stream of nothing but operators",
            b"%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 9 9] /Contents 4 0 R >>\nendobj\n\
4 0 obj\n<< /Length 44 >>\nstream\n\
Q Q Q Q ET ET S f W n BT Tj TJ ' \" cm gs Do\n\
endstream\nendobj\n\
trailer\n<< /Size 5 /Root 1 0 R >>\n%%EOF\n",
        ),
        (
            "a stream whose length lies",
            b"%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 9 9] /Contents 4 0 R >>\nendobj\n\
4 0 obj\n<< /Length 99999999 >>\nstream\n0 0 1 1 re f\nendstream\nendobj\n\
trailer\n<< /Size 5 /Root 1 0 R >>\n%%EOF\n",
        ),
        (
            "a startxref pointing past the end",
            b"%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 0 /Kids [] >>\nendobj\n\
startxref\n999999999\n%%EOF\n",
        ),
        (
            "a structure element that is its own kid",
            b"%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R /StructTreeRoot 5 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 9 9] /StructParents 0 >>\nendobj\n\
5 0 obj\n<< /Type /StructTreeRoot /K 6 0 R /RoleMap << /A /B /B /A >> >>\nendobj\n\
6 0 obj\n<< /S /A /Pg 3 0 R /K [6 0 R 0 6 0 R] >>\nendobj\n\
trailer\n<< /Size 7 /Root 1 0 R >>\n%%EOF\n",
        ),
        (
            "a parent tree that points at the structure root",
            b"%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R /StructTreeRoot 5 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 9 9] /StructParents 0 >>\nendobj\n\
5 0 obj\n<< /Type /StructTreeRoot /K [<< /S /P /Pg 3 0 R /K 0 >>] /ParentTree 5 0 R >>\nendobj\n\
trailer\n<< /Size 6 /Root 1 0 R >>\n%%EOF\n",
        ),
        (
            "an inline property list with no end",
            b"%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 9 9] /Contents 4 0 R >>\nendobj\n\
4 0 obj\n<< /Length 62 >>\nstream\n\
/P << /MCID << /MCID << /MCID 1 >> BDC 0 0 1 1 re f EMC EMC\n\
endstream\nendobj\n\
trailer\n<< /Size 5 /Root 1 0 R >>\n%%EOF\n",
        ),
        (
            "nested dictionaries far past any real depth",
            b"%PDF-1.7\n1 0 obj\n<< /A << /A << /A << /A << /A << /A << /A << /A \
<< /A << /A << /A << /A << /A << /A << /A << /A << /A << /A << /A << /A \
<< /A 1 >> >> >> >> >> >> >> >> >> >> >> >> >> >> >> >> >> >> >> >>\nendobj\n\
trailer\n<< /Size 2 /Root 1 0 R >>\n%%EOF\n",
        ),
    ];

    for (name, bytes) in cases {
        let _guard = Guard(name);
        exercise(bytes.to_vec());
    }
}

/// FDF and XFDF (`tinker_pdf::form_data`), damaged the same way: the four
/// hand-authored fixtures in `tests/form_data/` and the seeds of
/// `fuzz/corpus/form_data/`. The run is the fuzz target's own, over every
/// reader: whatever one reads is written back out and read again, because
/// the writers take names and values a hostile file chose, and what a whole
/// FDF file says is put into a form. `fuzz/fuzz_targets/form_data.rs` is the
/// deep version of this; this is the one that runs on every commit.
///
/// The annotations of a file have a reader of their own, which has the seeds of
/// `fuzz/corpus/form_data/` whose names say that they are of it, damaged in the
/// same way: whatever it reads of one is written, read again and put into a
/// document, as the target does it.
#[test]
fn mutated_form_data_never_panics() {
    let tests = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/form_data");
    let seeds = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/corpus/form_data");
    let mut inputs: Vec<(String, Vec<u8>)> = Vec::new();
    for name in [
        "form-fields.fdf",
        "hierarchy.fdf",
        "form-fields.xfdf",
        "hierarchy.xfdf",
    ] {
        let bytes = std::fs::read(tests.join(name)).unwrap_or_default();
        assert!(
            !bytes.is_empty(),
            "{name} is missing, so this proves nothing"
        );
        inputs.push((name.to_string(), bytes));
    }
    let seeds = std::fs::read_dir(&seeds).expect("the target has a corpus");
    let mut seeds: Vec<(String, Vec<u8>)> = seeds
        .flatten()
        .map(|seed| {
            let bytes = std::fs::read(seed.path()).expect("a seed reads");
            (seed.file_name().to_string_lossy().into_owned(), bytes)
        })
        .collect();
    seeds.sort();
    seeds.retain(|(name, _)| !inputs.iter().any(|(there, _)| there == name));
    assert!(!seeds.is_empty(), "no seed, so this proves less");

    let (mut read, mut applied, mut refused) = (0, 0, 0);
    let mut exercise = |label: &str, bytes: &[u8]| {
        let _guard = Guard(label);
        let found = form_data::exercise(bytes);
        read += usize::from(found.is_fdf || found.is_xfdf);
        applied += usize::from(found.is_applied);
        refused += usize::from(found.is_fdf && !found.is_applied);
        found.is_fdf || found.is_xfdf
    };
    for (cases, inputs) in [(2000, &inputs), (1000, &seeds)] {
        for (name, original) in inputs {
            assert!(exercise(name, original), "{name} is not read");
            let mut rng = Rng(0xF0F0_1207_8000_0001 ^ name.len() as u64);
            for case in 0..sweep(cases) {
                let mutated = mutate(original, &mut rng);
                exercise(&format!("{name} case {case}"), &mutated);
            }
        }
    }
    assert!(
        read > 0 && applied > 0 && refused > 0,
        "{read} were read, of which the form took {applied} and refused {refused}, so a part of \
         this proves nothing"
    );

    let corpus = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/corpus/form_data");
    let seeds = std::fs::read_dir(corpus).expect("the target has a corpus");
    let mut seeds: Vec<PathBuf> = seeds.flatten().map(|seed| seed.path()).collect();
    seeds.sort();
    let (mut had, mut damaged) = (0, 0);
    for seed in &seeds {
        let name = seed.file_name().unwrap_or_default().to_string_lossy();
        let original = std::fs::read(seed).expect("a seed reads");
        let _guard = Guard(&name);
        let read = form_annotations::exercise(&original);
        if !name.starts_with("annots-") {
            continue;
        }
        assert!(read.is_ok_and(|annotations| annotations > 0), "{name}");
        had += 1;
        let mut rng = Rng(0x0041_4e4e_4f54_0001 ^ name.len() as u64);
        for case in 0..sweep(2000) {
            let label = format!("{name} case {case}");
            let _guard = Guard(&label);
            let annotations = form_annotations::exercise(&mutate(&original, &mut rng));
            damaged += annotations.unwrap_or_default();
        }
    }
    assert!(had > 0 && damaged > 0, "no annotation was read of a seed");
}

/// Annotated content text (`DocumentBuilder::add_content_text`): the seeds of
/// `fuzz/corpus/content_text/`, each of which is pages, cut at every byte and
/// damaged the same way. The run is the fuzz target's own, which holds a
/// refused text to leaving nothing in the document and an accepted one to a
/// document without a defect whose pages are content without a slip.
#[test]
fn mutated_content_texts_are_pages_or_leave_nothing() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/corpus/content_text");
    let seeds = std::fs::read_dir(&dir).expect("the target has a corpus");
    let mut seeds: Vec<(String, Vec<u8>)> = seeds
        .flatten()
        .map(|seed| {
            let text = std::fs::read(seed.path()).expect("a seed reads");
            (seed.file_name().to_string_lossy().into_owned(), text)
        })
        .collect();
    seeds.sort();
    assert!(!seeds.is_empty(), "no seed, so this proves nothing");

    let (mut made, mut refused) = (0, 0);
    for (name, seed) in &seeds {
        if let Err(slip) = content_text::exercise(seed) {
            // A font named by its collection needs the registry's CMaps.
            let refused = cfg!(not(feature = "cmap-predefined")) && name == "cjk";
            assert!(refused, "the seed {name} is no pages: {slip}");
        }
        let mut rng = Rng(0x0043_5458_0001 ^ name.len() as u64);
        let cut = (0..seed.len()).map(|at| seed[..at].to_vec());
        let damaged = (0..sweep(4000)).map(|_| mutate(seed, &mut rng));
        for (case, text) in cut.chain(damaged).enumerate() {
            let label = format!("{name} case {case}");
            let _guard = Guard(&label);
            match content_text::exercise(&text) {
                Ok(_) => made += 1,
                Err(_) => refused += 1,
            }
        }
    }
    assert!(
        made > 0 && refused > 0,
        "{made} were pages and {refused} none, so one half of this proves nothing"
    );
}

/// What the form data readers hand back stays inside `MAX_FORM_DATA_BYTES`,
/// on every shape that once multiplied a small file into a large allocation,
/// at every scale from small to past the budget.
///
/// Each shape repeats one thing the file says once: a field's 32 KiB name in
/// every warning met inside it, in FDF and in XFDF; one indirect `/T` in every
/// name beneath it, down a chain of nested field objects; one indirect `/V`
/// in every field; a 32 KiB inline name in every kid's. Before the budget the
/// largest of these asked for 184 MB, more than 1 GB, 394 MB, 128 MiB and
/// 148 MB, from under 150 KiB each. At every scale a read either refuses the
/// file whole (`FormDataError::TooLarge`) or hands back no more than the
/// budget — counted from what it handed back, so a copy the accounting forgot
/// shows here — and the largest scale of every shape is refused. A `/Kids`
/// array whose entries name it as their own `/Kids` is here too: it was
/// walked `2^256` times, and now returns.
#[test]
fn form_data_hands_back_no_more_than_its_budget() {
    use tinker_pdf::form_data::{read_fdf, read_xfdf, FormDataError};

    type Shape<'a> = (
        &'a str,
        bool,
        Box<dyn Fn(usize) -> Vec<u8> + 'a>,
        [usize; 5],
    );

    fn fdf(fields: &str, objects: &str) -> Vec<u8> {
        format!(
            "%FDF-1.2\n1 0 obj\n<< /FDF << /Fields [ {fields} ] >> >>\nendobj\n{objects}\
             trailer\n<< /Root 1 0 R >>\n%%EOF\n"
        )
        .into_bytes()
    }
    let name = "n".repeat(32 * 1024);
    let shared = format!("2 0 obj\n({})\nendobj\n", "s".repeat(16 * 1024));
    let shapes: Vec<Shape<'_>> = vec![
        (
            "unread keys in a long-named field",
            false,
            Box::new(|n| {
                let keys: String = (0..n).map(|i| format!("/K{i} 1 ")).collect();
                fdf(&format!("<< /T ({name}) /V (x) {keys} >>"), "")
            }),
            [250, 500, 1000, 2000, 4000],
        ),
        (
            "one indirect /T down a chain of field objects",
            false,
            Box::new(|n| {
                let mut objects = shared.clone();
                for level in 0..n {
                    let kids = if level + 1 == n {
                        String::new()
                    } else {
                        format!("/Kids [ {} 0 R ]", level + 11)
                    };
                    objects.push_str(&format!(
                        "{} 0 obj\n<< /T 2 0 R /V (x) {kids} >>\nendobj\n",
                        level + 10
                    ));
                }
                fdf("10 0 R", &objects)
            }),
            [16, 32, 64, 128, 256],
        ),
        (
            "one indirect /V in every field",
            false,
            Box::new(|n| {
                let fields: String = (0..n)
                    .map(|i| format!("<< /T (f{i}) /V 2 0 R >> "))
                    .collect();
                fdf(&fields, &shared)
            }),
            [300, 600, 1200, 2400, 5000],
        ),
        (
            "kids beneath a long inline name",
            false,
            Box::new(|n| {
                let kids = "<< /T (a) /V (v) >> ".repeat(n);
                fdf(&format!("<< /T ({name}) /Kids [ {kids} ] >>"), "")
            }),
            [250, 500, 1000, 2000, 4000],
        ),
        (
            "unread XFDF elements in a long-named field",
            true,
            Box::new(|n| {
                format!(
                    "<xfdf><fields><field name=\"{name}\">{}<value>v</value></field></fields></xfdf>",
                    "<x/>".repeat(n)
                )
                .into_bytes()
            }),
            [250, 500, 1000, 2000, 4000],
        ),
    ];

    for (label, xml, build, scales) in &shapes {
        for (at, &scale) in scales.iter().enumerate() {
            let bytes = build(scale);
            assert!(
                bytes.len() < 150 * 1024,
                "{label} at {scale}: the input is small"
            );
            let read = if *xml {
                read_xfdf(&bytes)
            } else {
                read_fdf(&bytes)
            };
            match read {
                Ok(data) => {
                    assert!(
                        held(&data) <= MAX_FORM_DATA_BYTES,
                        "{label} at {scale}: {} bytes handed back",
                        held(&data)
                    );
                    assert!(at + 1 < scales.len(), "{label}: the largest is read");
                }
                Err(error) => assert_eq!(error, FormDataError::TooLarge, "{label} at {scale}"),
            }
        }
    }

    let doubling = fdf(
        "<< /T (r) /Kids 5 0 R >>",
        "5 0 obj\n[ << /T (a) /Kids 5 0 R >> << /T (b) /Kids 5 0 R >> ]\nendobj\n",
    );
    let data = read_fdf(&doubling).expect("a self-naming /Kids array reads, and returns");
    assert!(held(&data) < 1024);
}

/// What `data` holds, counted the way the budget counts it.
fn held(data: &FormData) -> usize {
    let value = |value: &FieldValue| match value {
        FieldValue::Text(text) | FieldValue::State(text) => text.len(),
        FieldValue::Many(values) => values.iter().map(|v| size_of::<String>() + v.len()).sum(),
        _ => 0,
    };
    let fields: usize = data
        .fields
        .iter()
        .map(|f| size_of::<FieldData>() + f.name.len() + value(&f.value))
        .sum();
    let warnings: usize = data
        .warnings
        .iter()
        .map(|w| {
            size_of::<FormDataWarning>()
                + match w {
                    FormDataWarning::NotRead { what, field }
                    | FormDataWarning::Unreadable { what, field }
                    | FormDataWarning::PartUnreadable { what, field } => what.len() + field.len(),
                    FormDataWarning::ValueUnreadable { field }
                    | FormDataWarning::TreeCut { field } => field.len(),
                    _ => 0,
                }
        })
        .sum();
    fields + warnings + data.source.as_ref().map_or(0, String::len)
}

/// What a whole FDF file (`FdfFile::read`) says beside the names and the
/// values has as much room again, on every shape that has one entry in many
/// places: a rich text or a list of options in every field, a script under
/// every name, a file under every place of a list, a template on every page.
/// At every scale the values are read, what there is of the rest is within the
/// room, and whatever has found none is told; the largest scale of every shape
/// is past it.
#[test]
fn a_whole_fdf_file_says_no_more_than_there_is_room_for() {
    fn of_fields(fields: &[FdfField]) -> usize {
        let fields = fields.iter().map(|field| {
            let options = field.options.iter().flatten();
            let options = options.map(|option| {
                let appearance = option.appearance.as_ref().map_or(0, Vec::len);
                size_of::<FdfOption>() + option.text.len() + appearance
            });
            let options: usize = options.sum();
            let rich_text = field.rich_text.as_ref().map_or(0, String::len);
            size_of::<FdfField>() + field.name.len() + rich_text + options
        });
        fields.sum()
    }
    /// What is beside the values, counted the way its room is.
    fn beside(file: &FdfFile) -> usize {
        let embedded = file.embedded.iter();
        let embedded = embedded.map(|file| size_of::<FdfNamedFile>() + file.name.len());
        let scripts = file.scripts.document.iter();
        let scripts =
            scripts.map(|(name, script)| size_of::<(String, String)>() + name.len() + script.len());
        let templates = file.pages.iter().flat_map(|page| &page.templates);
        let templates = templates.map(|template| {
            size_of::<FdfTemplate>() + template.page.name.len() + of_fields(&template.fields)
        });
        let pages = file.pages.len() * size_of::<FdfPage>() + templates.sum::<usize>();
        of_fields(&file.fields) + embedded.sum::<usize>() + scripts.sum::<usize>() + pages
    }

    let shared = "s".repeat(16 * 1024);
    let fields = |n: usize, entry: &str| -> String {
        let fields = (0..n).map(|i| format!("<< /T (f{i}) /V (v) {entry} >> "));
        format!("/Fields [{}]", fields.collect::<String>())
    };
    type Shape<'a> = (&'a str, &'a dyn Fn(usize) -> String, String, [usize; 4]);
    let shapes: [Shape<'_>; 6] = [
        (
            "one rich text in every field",
            &|n| fields(n, "/RV 2 0 R"),
            format!("({shared})"),
            [1000, 2000, 4500, 5500],
        ),
        (
            "one list of options in every field",
            &|n| fields(n, "/Opt 2 0 R"),
            format!("[{}]", "()".repeat(8 * 1024)),
            [50, 100, 300, 500],
        ),
        (
            "one script under every name",
            &|n| format!("/JavaScript << /Doc [{}] >>", "2 0 R ".repeat(2 * n)),
            format!("({shared})"),
            [500, 1000, 2500, 3500],
        ),
        (
            "one file in every place of a list",
            &|n| format!("/EmbeddedFDFs [{}]", "2 0 R ".repeat(n)),
            format!("({shared})"),
            [1000, 2000, 4500, 5500],
        ),
        (
            "one template on every page",
            &|n| format!("/Pages [{}]", "<< /Templates 2 0 R >> ".repeat(n)),
            format!("[<< /TRef << /Name ({shared}) >> >>]"),
            [1000, 2000, 4500, 5500],
        ),
        (
            "one field of a template on every page",
            &|n| format!("/Pages [{}]", "<< /Templates 2 0 R >> ".repeat(n)),
            format!("[<< /TRef << /Name (t) >> /Fields [<< /T (f) /RV ({shared}) >>] >>]"),
            [1000, 2000, 4500, 5500],
        ),
    ];
    for (label, entries, object, scales) in shapes {
        for (at, scale) in scales.into_iter().enumerate() {
            let bytes = format!(
                "%FDF-1.2\n1 0 obj\n<< /FDF << {} >> >>\nendobj\n2 0 obj\n{object}\nendobj\n\
                 trailer\n<< /Root 1 0 R >>\n%%EOF\n",
                entries(scale)
            );
            let label = format!("{label} at {scale}");
            assert!(bytes.len() < 200 * 1024, "{label}: the input is small");
            let file = FdfFile::read(bytes.as_bytes()).expect("its values are few");
            let (values, beside) = (held(&file.data), beside(&file));
            assert!(values <= MAX_FORM_DATA_BYTES, "{label}: {values} of values");
            assert!(beside <= MAX_FORM_DATA_BYTES, "{label}: {beside} beside");
            let is_whole = file.data.warnings.is_empty();
            assert_eq!(is_whole, at < 2, "{label}: what has no room is told");
            assert!(
                is_whole || beside > MAX_FORM_DATA_BYTES / 2,
                "{label}: {beside}"
            );
            let is_a_field = entries(1).starts_with("/Fields");
            let there = file.data.fields.len();
            assert_eq!(there, if is_a_field { scale } else { 0 }, "{label}");
        }
    }
}

/// One-file documents that are not PDFs (tier 5's formats row), damaged the
/// same way: a standalone SVG, alone and behind a prolog longer than the first
/// window, a loose XHTML file, tag soup, and a PNG, JPEG, TIFF and BMP each opened
/// bare. The sniff, the XML prolog walk, the `data:` URL and base64 readers, the
/// cascade and the image embedders all see hostile bytes here, buffered and
/// streamed. `fuzz/fuzz_targets/standalone.rs` is the deep version.
#[test]
fn mutated_standalone_documents_never_panic() {
    let png = {
        let mut out = b"\x89PNG\r\n\x1A\n\0\0\0\rIHDR\0\0\0\x02\0\0\0\x02\x08\x02\0\0\0".to_vec();
        out.extend_from_slice(
            b"\xFD\xD4\x9A\x73\0\0\0\x0CIDATx\x9Cc\xF8\xCF\xC0\0\0\x03\x01\x01\0",
        );
        out.extend_from_slice(b"\xC9\xFE\x92\xEF\0\0\0\0IEND\xAEB`\x82");
        out
    };
    let inputs: Vec<(&str, Vec<u8>)> = vec![
        (
            "svg",
            concat!(
                r##"<?xml version="1.0"?><!-- a comment --><svg xmlns="http://www.w3.org/2000/svg" "##,
                r##"xmlns:xlink="http://www.w3.org/1999/xlink" width="40" height="20" viewBox="0 0 40 20">"##,
                r##"<rect width="20" height="20" fill="#f00"/><circle cx="30" cy="10" r="5"/>"##,
                r##"<text x="2" y="15" font-size="8">Hi</text>"##,
                r##"<image width="4" height="4" xlink:href="data:image/png;base64,iVBORw0KGgo="/></svg>"##
            )
            .as_bytes()
            .to_vec(),
        ),
        (
            "xhtml",
            concat!(
                r#"<?xml version="1.0" encoding="utf-8"?><html xmlns="http://www.w3.org/1999/xhtml">"#,
                r#"<head><title>t</title><style>p { margin: 1em; font-size: 14px } h1 { color: red }</style>"#,
                r#"<link rel="stylesheet" href="a.css"/></head><body><h1 id="a">Head</h1>"#,
                r##"<p>one <b>two</b> <a href="#a">three</a></p><ul><li>x</li></ul>"##,
                r#"<table><tr><td>c</td></tr></table><img src="data:,abc"/></body></html>"#
            )
            .as_bytes()
            .to_vec(),
        ),
        (
            "soup",
            b"<!DOCTYPE html><html><body><p>a<p>b<br><img src=x></body>".to_vec(),
        ),
        (
            "mathml",
            concat!(
                r#"<?xml version="1.0" encoding="utf-8"?><html xmlns="http://www.w3.org/1999/xhtml">"#,
                r#"<head><title>t</title></head><body><p>Let <math "#,
                r#"xmlns="http://www.w3.org/1998/Math/MathML"><msubsup><mi>x</mi><mi>i</mi>"#,
                r#"<mn>2</mn></msubsup><mo>≤</mo><mn>4</mn></math> hold.</p>"#,
                r#"<math xmlns="http://www.w3.org/1998/Math/MathML" display="block"><munderover>"#,
                r#"<mo>∑</mo><mrow><mi>i</mi><mo>=</mo><mn>1</mn></mrow><mi>n</mi></munderover>"#,
                r#"<mfrac linethickness="2px"><mi>a</mi><mroot><mi>b</mi><mn>3</mn></mroot></mfrac>"#,
                r#"<mfenced open="[" separators=";"><mi>u</mi><mi>v</mi></mfenced><mo>(</mo>"#,
                r#"<mtable columnalign="left"><mtr><mtd><mn>1</mn></mtd><mtd><mi>y</mi></mtd></mtr>"#,
                r#"<mtr><mtd><mo>-</mo></mtd></mtr></mtable><mo>)</mo><mover accent="true"><mi>w</mi>"#,
                r#"<mo>^</mo></mover><mtext>if #1 {a} $5 \\</mtext></math></body></html>"#
            )
            .as_bytes()
            .to_vec(),
        ),
        (
            "fb2",
            concat!(
                "<?xml version=\"1.0\" encoding=\"utf-8\"?><FictionBook ",
                "xmlns=\"http://www.gribuser.ru/xml/fictionbook/2.0\" ",
                "xmlns:l=\"http://www.w3.org/1999/xlink\"><description><title-info>",
                "<author><first-name>A</first-name></author><book-title>T</book-title>",
                "<coverpage><image l:href=\"#c\"/></coverpage></title-info></description>",
                "<body><title><p>T</p></title><section id=\"s\"><title><p>One</p></title>",
                "<p>a <emphasis>b</emphasis> <a l:href=\"#n\" type=\"note\">1</a></p>",
                "<poem><stanza><v>v</v></stanza></poem><image l:href=\"#c\"/>",
                "<table><tr><td>c</td></tr></table></section></body>",
                "<body name=\"notes\"><section id=\"n\"><p>note</p></section></body>",
                "<binary id=\"c\" content-type=\"image/png\">iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGP4z8AAAAMBAQDJ/pLvAAAAAElFTkSuQmCC</binary>",
                "</FictionBook>"
            )
            .as_bytes()
            .to_vec(),
        ),
        ("png", png),
        (
            "jpeg",
            b"\xFF\xD8\xFF\xC0\0\x0B\x08\0\x08\0\x08\x01\x01\x11\0\xFF\xD9".to_vec(),
        ),
        (
            "svg behind a long prolog",
            format!(
                "<?xml version=\"1.0\"?>\n<!--{}-->\n<!DOCTYPE svg [\n<!ENTITY a \"b>\">\n]>\n\
                 <svg xmlns=\"http://www.w3.org/2000/svg\" width=\"9\" height=\"9\"/>",
                " a licence, a line at a time\n".repeat(150)
            )
            .into_bytes(),
        ),
        (
            "bmp",
            [
                b"BM\x46\0\0\0\0\0\0\0\x36\0\0\0".as_slice(),
                b"\x28\0\0\0\x02\0\0\0\x02\0\0\0\x01\0\x18\0\0\0\0\0\x10\0\0\0",
                &[0; 16],
                b"\0\0\xFF\0\xFF\0\0\0\xFF\0\0\xFF\xFF\xFF\0\0",
            ]
            .concat(),
        ),
        (
            "tiff",
            b"II\x2A\0\x08\0\0\0\x03\0\0\x01\x03\0\x01\0\0\0\x02\0\0\0\x01\x01\x03\0\x01\0\0\0\x02\0\0\0\x11\x01\x04\0\x01\0\0\0\x30\0\0\0\0\0\0\0\xFF\x00\xFF\x00"
                .to_vec(),
        ),
    ];
    for (name, original) in &inputs {
        assert!(
            tinker_pdf::standalone::sniff(original).is_some(),
            "{name} is not sniffed, so its sweep would test the PDF parser"
        );
        let mut rng = Rng(0x0005_7A4D_A10E ^ name.len() as u64);
        for case in 0..sweep(400) {
            let mutated = mutate(original, &mut rng);
            let label = format!("{name} case {case}");
            let _guard = Guard(&label);
            exercise(mutated.clone());
            // The FB2 translation writes every element it opens and closes it,
            // so what it hands the reader is XML wherever the FB2 was — the
            // property `fuzz/fuzz_targets/fb2.rs` holds deeply.
            #[cfg(feature = "fb2")]
            if *name == "fb2" {
                if let Some(xhtml) = tinker_pdf::fb2::to_xhtml(&mutated) {
                    let dom = tinker_pdf::epub::read::markup(
                        xhtml.as_bytes(),
                        &tinker_pdf_xml::Limits::DEFAULT,
                    );
                    assert!(
                        dom.defects.is_empty(),
                        "{label}: the translation is not XML: {:?}",
                        dom.defects
                    );
                }
            }
            // The creation call reads the same markup through the same reader
            // with a stylesheet of the caller's in front, and what it builds is
            // finished and opened like anything else.
            #[cfg(feature = "html")]
            if matches!(*name, "xhtml" | "soup" | "mathml") {
                use tinker_pdf::{DocumentBuilder, FromHtml, PageBox};
                if let Ok((builder, _)) = DocumentBuilder::from_html(
                    &mutated,
                    "p { margin: 1em } h1 { font-size: 2em } @import url(x.css);",
                    PageBox::new(300.0, 200.0),
                ) {
                    let bytes = builder.finish();
                    authored(&format!("{label}, built from HTML"), &bytes);
                    exercise(bytes);
                }
            }
            if case % 4 == 0 {
                exercise_streamed(mutated);
            }
        }
    }
}

/// `data` as a gzip file (RFC 1952 2.3), its data deflated, or stored where it
/// `is_stored` and so all in the clear.
fn gzip(data: &[u8], is_stored: bool) -> Vec<u8> {
    let mut out = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 255];
    if is_stored {
        let len = u16::try_from(data.len()).expect("one stored block");
        out.push(1);
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&(!len).to_le_bytes());
        out.extend_from_slice(data);
    } else {
        out.extend_from_slice(&tinker_pdf_filters::deflate(data));
    }
    out.extend_from_slice(&tinker_pdf_filters::crc32(data).to_le_bytes());
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out
}

/// Documents in gzip files: a whole wrapping round a damaged document, which goes
/// on to every reader there is, and a damaged one round a whole document, which
/// has to be refused, or read by what lies in it in the clear.
#[test]
fn mutated_gzip_files_never_panic() {
    let svg = b"<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"9\" height=\"9\"/>";
    let mut inputs = fixtures();
    inputs.retain(|(_, bytes)| bytes.len() < 60_000);
    assert!(!inputs.is_empty(), "no fixture to wrap");
    inputs.push(("a drawing".to_owned(), svg.to_vec()));
    for (name, original) in &inputs {
        let mut rng = Rng(0x0006_71B5_0C7E ^ name.len() as u64);
        for case in 0..sweep(100) {
            let label = format!("{name} case {case}, in a gzip file");
            let _guard = Guard(&label);
            let is_stored = case % 2 == 0;
            exercise(gzip(&mutate(original, &mut rng), is_stored));
            let damaged = mutate(&gzip(original, is_stored), &mut rng);
            exercise(damaged.clone());
            exercise_streamed(damaged);
        }
    }
}

/// HTML's tokenizer and tree builder (`tinker_pdf_xml::html`, tier 5's formats
/// row) over mutated tag soup: the foster-parenting, adoption-agency,
/// foreign-content, template and text-state seeds the fuzz target starts
/// from, under the shipped limits and under tight ones. Each tree must be a
/// tree — every node reached once, every child naming its parent — and the
/// EPUB tree the facade builds from it no deeper than the XML reader's cap.
/// `fuzz/fuzz_targets/html.rs` is the deep version.
#[cfg(feature = "html")]
#[test]
fn mutated_tag_soup_never_panics_the_html_parser() {
    use tinker_pdf_xml::html::{self, Document, Namespace};
    use tinker_pdf_xml::Limits;

    fn check(document: &Document, limits: &Limits, label: &str) {
        let nodes = document.nodes();
        assert!(
            nodes.len() <= limits.max_tokens + 16,
            "{label}: past the cap"
        );
        let mut seen = vec![false; nodes.len()];
        let mut stack = vec![0usize];
        while let Some(at) = stack.pop() {
            assert!(!seen[at], "{label}: node {at} reached twice");
            seen[at] = true;
            for &child in &nodes[at].children {
                assert_eq!(nodes[child].parent, Some(at), "{label}: a child's parent");
                stack.push(child);
            }
            if let Some(contents) = nodes[at].element().and_then(|e| e.template_contents) {
                stack.push(contents);
            }
        }
    }

    let seeds: [&[u8]; 9] = [
        b"<!DOCTYPE html><html><body><p>one<p>two<br><li>three &amp four &nbsp five</body>",
        b"<table><b><tr><td>cell</td>text<td>x</table>after",
        b"<p><b>1<i>2</b>3</i>4<a href=x>5<div>6</a>7</div>",
        b"<svg viewbox=\"0 0 1 1\"><foreignobject><p>html</p></foreignobject></svg>\
          <math><mi>x</mi><annotation-xml encoding=\"text/html\"><b>y</b></annotation-xml></math>",
        b"<template><td>a</td><tr></tr></template><select><option>1<optgroup><option selected>2</select>",
        b"<title>t &lt; <b></title><textarea>\nkept</textarea><script><!--<script>x</script>--></script>",
        b"<meta charset=windows-1251><p>\xcf\xf0\xe8 &#x80; &#0; &notit; &CounterClockwiseContourIntegral;",
        b"<!DOCTYPE html PUBLIC \"-//W3C//DTD HTML 4.01 Transitional//EN\"><p><table><caption>c<col>",
        b"<select><button><selectedcontent>w</selectedcontent></button><b><div><option>one<option selected>\
          two</b></div><table><td><option selected>in</td><option>out</table></select><select multiple>\
          <selectedcontent></selectedcontent><option>a<template>t</template><option>b",
    ];
    let contexts = [
        (Namespace::Html, "body"),
        (Namespace::Html, "td"),
        (Namespace::Html, "template"),
        (Namespace::Svg, "svg"),
    ];
    let tight = Limits {
        max_depth: 8,
        max_attributes: 2,
        max_name_len: 8,
        max_tokens: 64,
        max_html_active_formatting: 2,
        max_html_clone_bytes: 64,
    };
    for (index, seed) in seeds.iter().enumerate() {
        let mut rng = Rng(0x0048_544D_4C00 ^ index as u64);
        for case in 0..sweep(300) {
            let mutated = mutate(seed, &mut rng);
            let label = format!("html seed {index} case {case}");
            let _guard = Guard(&label);
            for limits in [Limits::DEFAULT, tight] {
                let document = html::parse_bytes(&mutated, &limits);
                check(&document, &limits, &label);
                let dom = tinker_pdf::epub::xhtml::from_html(&document, &limits);
                for (at, node) in dom.nodes.iter().enumerate() {
                    assert!(node.parent.is_none_or(|p| p < at), "{label}: order");
                }
                let (text, _) = html::decode(&mutated);
                let context = contexts[case % contexts.len()];
                check(
                    &html::parse_fragment(&text, context, &limits),
                    &limits,
                    &label,
                );
            }
        }
    }
}

/// An SVG `<style>` element's at-rules (the SVG-in-the-spine row), mutated:
/// `@media` blocks nested and damaged, `@font-face` rules cut short, and
/// `@import`s answered with the document itself under the name asked for —
/// so a mutation that leaves an `@import` at the top of the file makes the
/// file its own stylesheet, and a repeated name is a cycle. Every read must
/// hold the bytes every import shares to `MAX_CSS_BYTES` and one sheet past
/// it, and the loose SVG must open, its `data:` imports read.
/// `fuzz/fuzz_targets/svg.rs` is the deep version.
#[cfg(feature = "svg")]
#[test]
fn mutated_svg_style_sheets_never_panic_and_hold_their_bytes() {
    use std::cell::Cell;
    use tinker_pdf_css::ImportResolver;

    struct Itself<'a> {
        body: &'a [u8],
        bytes: Cell<usize>,
    }
    impl ImportResolver for Itself<'_> {
        fn resolve(&self, href: &str, _: Option<&str>) -> Option<(String, Vec<u8>)> {
            self.bytes.set(self.bytes.get() + self.body.len());
            Some((href.to_owned(), self.body.to_vec()))
        }
    }

    let seed = concat!(
        "<!-- ;@import 'n'; @import 'o' print; --><svg xmlns=\"http://www.w3.org/2000/svg\" ",
        "width=\"10\" height=\"10\"><style>@import 'm'; @import url(n) all and (min-width: 5px);",
        "@import url('data:text/css,rect%7Bfill%3Ared%7D');",
        "@media print { rect { fill: lime } @media (orientation: portrait) { circle { fill: blue } } }",
        "@font-face { font-family: F; src: url(data:font/ttf;base64,AAEAAA==) format('truetype') }",
        "@keyframes k { from { opacity: 0 } } rect { stroke: black } @import 'late';</style>",
        "<rect width=\"5\" height=\"5\"/><circle cx=\"7\" cy=\"7\" r=\"2\"/>",
        "<text x=\"1\" y=\"9\" font-family=\"F\">x</text></svg>"
    )
    .as_bytes();
    let cap = tinker_pdf_css::limits::MAX_CSS_BYTES;
    let mut rng = Rng(0x0053_5647_4053);
    for case in 0..sweep(600) {
        let mutated = mutate(seed, &mut rng);
        let label = format!("svg style case {case}");
        let _guard = Guard(&label);
        let itself = Itself {
            body: &mutated,
            bytes: Cell::new(0),
        };
        let _ = tinker_pdf_svg::read_with(
            &mutated,
            Some((100.0, 100.0)),
            &tinker_pdf_svg::Limits::DEFAULT,
            &tinker_pdf_svg::Context::new(&itself),
        );
        assert!(
            itself.bytes.get() <= cap + mutated.len(),
            "{label}: {} bytes imported past {cap}",
            itself.bytes.get()
        );
        if case % 4 == 0 {
            exercise(mutated);
        }
    }
}

/// An SVG's text measured for its box (the SVG-in-the-spine row): a run's
/// bounding-box paint waits for its `<text>`'s box as a mark in its place, so
/// the leaf is read here with a measurer over a drawing of every bounding-box
/// effect on text — a gradient, a pattern, a mask and a clip, on a `<text>`,
/// a `<tspan>` and a group, anchored, rotated and shifted — mutated, and no
/// mark may reach the caller as a colour; every fourth case is opened as a
/// loose file, whose facade reads it a second time with its own metrics.
/// `fuzz/fuzz_targets/svg.rs` is the deep version.
#[cfg(feature = "svg")]
#[test]
fn mutated_svg_text_boxes_never_panic_and_leak_no_mark() {
    use tinker_pdf_svg::{MeasureText, Node, Paint, RunMetrics, TextStyle};

    struct Halves;
    impl MeasureText for Halves {
        fn measure(&self, text: &str, font: &TextStyle) -> RunMetrics {
            #[allow(clippy::cast_precision_loss)]
            let count = text.chars().count() as f64;
            RunMetrics {
                advance: 0.5 * font.size * count,
                ascent: 0.8 * font.size,
                descent: 0.2 * font.size,
            }
        }
    }
    fn colours(nodes: &[Node], label: &str) {
        let paint = |paint: &Paint| match paint {
            Paint::Solid(colour) => assert!(
                colour.rgb.iter().all(|c| (0.0..=1.0).contains(c)),
                "{label}: a colour no document states: {colour:?}"
            ),
            Paint::Pattern(tile) => colours(&tile.nodes, label),
            _ => {}
        };
        for node in nodes {
            match node {
                Node::Path { fill, stroke, .. } | Node::Text { fill, stroke, .. } => {
                    paint(fill);
                    if let Some(stroke) = stroke {
                        paint(&stroke.paint);
                    }
                }
                Node::Group { nodes, mask, .. } => {
                    colours(nodes, label);
                    if let Some(mask) = mask {
                        colours(&mask.nodes, label);
                    }
                }
                _ => {}
            }
        }
    }

    let seed = concat!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"100\" height=\"100\">",
        "<linearGradient id=\"g\"><stop offset=\"0\" stop-color=\"red\"/>",
        "<stop offset=\"1\" stop-color=\"blue\"/></linearGradient>",
        "<pattern id=\"p\" width=\"0.5\" height=\"0.5\"><rect width=\"5\" height=\"5\"/>",
        "<text fill=\"url(#g)\">t</text></pattern>",
        "<mask id=\"m\"><rect width=\"100\" height=\"100\" fill=\"white\"/></mask>",
        "<clipPath id=\"c\" clipPathUnits=\"objectBoundingBox\"><rect width=\".5\" height=\"1\"/></clipPath>",
        "<text x=\"10\" y=\"20\" text-anchor=\"middle\" fill=\"url(#g) red\" stroke=\"url(#p)\" ",
        "mask=\"url(#m)\">AB<tspan dy=\"5\" fill=\"url(#p)\">CD</tspan><tspan y=\"40\" ",
        "rotate=\"30\" clip-path=\"url(#c)\">EF</tspan></text>",
        "<g clip-path=\"url(#c)\"><rect width=\"9\" height=\"9\"/>",
        "<text x=\"5\" y=\"60\" transform=\"scale(2)\" fill=\"url(#p)\">GH</text></g></svg>"
    )
    .as_bytes();
    let mut rng = Rng(0x0054_4558_5442);
    for case in 0..sweep(600) {
        let mutated = mutate(seed, &mut rng);
        let label = format!("svg text box case {case}");
        let _guard = Guard(&label);
        let limits = tinker_pdf_svg::Limits::DEFAULT;
        let measured = tinker_pdf_svg::read_with(
            &mutated,
            Some((100.0, 100.0)),
            &limits,
            &tinker_pdf_svg::Context::NONE.with_measure(&Halves),
        );
        if let Ok(scene) = &measured {
            colours(&scene.nodes, &label);
        }
        // Only a paint that would be `TextBoxUnmeasured` waits for a box, so
        // a document that names none reads the same with a measurer.
        if let Ok(plain) = tinker_pdf_svg::read(&mutated, Some((100.0, 100.0)), &limits) {
            if !plain
                .warnings
                .contains(&tinker_pdf_svg::Warning::TextBoxUnmeasured)
                && plain.warnings.len() < limits.max_warnings
            {
                assert!(
                    measured.as_ref() == Ok(&plain),
                    "{label}: nothing to measure, and it read differently"
                );
            }
        }
        if case % 4 == 0 {
            exercise(mutated);
        }
    }
}

/// Markdown is read from any bytes by a caller who says it is Markdown, so
/// every byte sequence is an input (tier 5's Markdown row). Two halves: the
/// shapes that make a CommonMark reader quadratic — a run of openers with no
/// closer, a line of a hundred thousand `>`, a paragraph of definitions, links
/// after a run of `[` — each written out at a size where a quadratic would be
/// minutes, and a real document mutated. Over both, the XHTML the translation
/// hands the reader must be **well-formed XML**, every time: raw HTML is
/// escaped, nothing else is passed through, and an inline that would nest past
/// the reader's depth cap is set without its element, so a `Truncated` of any
/// kind is a defect here. (Until the lane's review this accepted the depth cap
/// "by design", which is how three hundred nested `<em>` losing every block
/// after them went unflagged.)
/// `fuzz/fuzz_targets/markdown.rs` is the deep version.
#[cfg(feature = "markdown")]
#[test]
fn markdown_never_panics_hangs_or_hands_the_reader_bad_xml() {
    use tinker_pdf::epub::read::markup;
    use tinker_pdf::markdown::{to_html, to_xhtml};
    use tinker_pdf::OpenOptions;

    let n = 20_000;
    let mut shapes: Vec<(&str, String)> = vec![
        ("stars", "*a ".repeat(n)),
        (
            "nested emphasis",
            "*a ".repeat(n / 40) + "x" + &" a*".repeat(n / 40) + "\n\nafter\n",
        ),
        ("underscores", "_".repeat(n)),
        (
            "alternating",
            "_*".repeat(n / 2) + "x" + &"*_".repeat(n / 2),
        ),
        ("brackets", "[".repeat(n) + &"]".repeat(n)),
        ("images", "![".repeat(n / 2) + "x"),
        (
            "links after brackets",
            "[".repeat(n / 4) + &"[a](b) ".repeat(n / 4),
        ),
        ("open destinations", "[a](".repeat(n / 4)),
        (
            "nested parentheses",
            "[a](".to_owned() + &"(".repeat(n) + ")",
        ),
        ("comments", "<!--".repeat(n / 4)),
        ("instructions", "<?".repeat(n / 2)),
        ("cdata", "<![CDATA[".repeat(n / 8)),
        ("declarations", "<!X".repeat(n / 3)),
        ("open tags", "<a x=\"".repeat(n / 6)),
        ("open formulas", "<math>".repeat(n / 6)),
        (
            "formulas round a fault",
            "<math>".repeat(n / 13) + "<p>x</p>" + &"</math>".repeat(n / 13),
        ),
        (
            "formulas round a fault in a block",
            "<div>\n".to_owned()
                + &"<math>".repeat(n / 13)
                + "<p>x</p>"
                + &"</math>".repeat(n / 13),
        ),
        // A `<b>` left open is opened again in every paragraph after it.
        (
            "formulas that multiply",
            format!(
                "<math><mtext><p><b title=\"{}\">{}</mtext></math> ",
                "t".repeat(n / 40),
                "<p>x".repeat(n / 160)
            )
            .repeat(20),
        ),
        (
            "deep formulas",
            "> ".repeat(90)
                + &("<math>".to_owned()
                    + &"<mrow>".repeat(120)
                    + "x"
                    + &"</mrow>".repeat(120)
                    + "</math> ")
                    .repeat(20),
        ),
        (
            "entities",
            "&#".repeat(n / 2) + "&amp" + &"&x".repeat(n / 2),
        ),
        ("quotes", ">".repeat(5 * n) + "\n" + &"a\n".repeat(n / 10)),
        (
            "lists",
            (0..300)
                .map(|i| format!("{}- x\n", "  ".repeat(i)))
                .collect(),
        ),
        ("definitions", "[a]: /u\n".repeat(n / 8) + "text [a]"),
        (
            "references that multiply",
            format!("[a]: /{}\n\n{}", "d".repeat(n / 2), "[a]".repeat(n / 6)),
        ),
        ("tabs", "\t>\t-\t".repeat(n / 5)),
        ("fences", "```\n".repeat(n / 4)),
        (
            "controls",
            (0u8..32).map(char::from).collect::<String>().repeat(50),
        ),
    ];
    let mut ticks = String::new();
    for k in (1..=150).rev() {
        ticks.push_str(&"`".repeat(k));
        ticks.push('x');
    }
    shapes.push(("tick runs", ticks));

    let check = |name: &str, text: &str| {
        let _ = to_html(text);
        let (xhtml, _) = to_xhtml(text);
        let dom = markup(xhtml.as_bytes(), &tinker_pdf_xml::Limits::DEFAULT);
        assert!(
            dom.defects.is_empty(),
            "{name}: the XHTML did not read as XML: {:?}",
            dom.defects
        );
    };
    for (name, text) in &shapes {
        let _guard = Guard(name);
        check(name, text);
        if let Ok(doc) = Document::open_markdown(text.clone().into_bytes(), &OpenOptions::default())
        {
            let doc = synthesised(name, doc);
            let _ = doc.page_count();
            if let Some(page) = doc.page(0) {
                let _ = page.text();
            }
        }
    }

    let note = "# Title\n\nSome *emphasis*, `code`, [a link](http://x.org \"t\") and ![pic](p.png).\n\n\
                > - quoted list\n>   continued\n\n1. one\n2. two\n\n    indented\n\n```\nfenced\n```\n\n\
                <div>raw</div>\n\n[ref]: /url\n\n\
                Let <math><mi>x</mi><mo stretchy=false>*</mo><mtext><b a='1'>b</b></mtext></math>.\n\n\
                <math display=\"block\">\n<mfrac><mn>1</mn><mn>2</mn></mfrac>&sum;\n</math>\n";
    let mut rng = Rng(0x4D41_524B_444F_574E);
    for case in 0..sweep(2000) {
        let mutated = mutate(note.as_bytes(), &mut rng);
        let label = format!("markdown case {case}");
        let _guard = Guard(&label);
        let text = String::from_utf8_lossy(&mutated).into_owned();
        check(&label, &text);
        if case % 8 == 0 {
            if let Ok(doc) = Document::open_markdown(mutated, &OpenOptions::default()) {
                let doc = synthesised(&label, doc);
                let _ = doc.page_count();
                if let Some(page) = doc.page(0) {
                    let _ = page.text();
                    let _ = page.render(&RenderOptions {
                        scale: 0.25,
                        ..RenderOptions::default()
                    });
                }
            }
        }
    }
}

/// A plain text (`plain_text.rs`) refuses nothing but its length: shapes that each lean
/// on one thing it does, and texts in each encoding with bytes of them changed, all open
/// as a document that holds, however little of them is a text.
#[cfg(feature = "text")]
#[test]
fn damaged_plain_texts_open_and_never_panic() {
    use tinker_pdf::OpenOptions;
    struct Guard<'a>(&'a str);
    impl Drop for Guard<'_> {
        fn drop(&mut self) {
            if std::thread::panicking() {
                eprintln!("the text of {}", self.0);
            }
        }
    }
    let hold = |label: &str, bytes: Vec<u8>, options: &OpenOptions| {
        let _guard = Guard(label);
        let document = Document::open_text(bytes, options).expect("a text opens");
        let document = synthesised(label, document);
        assert!(document.page_count() > 0);
        let page = document.page(0).expect("a page");
        let _ = page.text();
        let _ = page.render(&RenderOptions {
            scale: 0.25,
            ..RenderOptions::default()
        });
    };

    let page = OpenOptions::default();
    // Hardly wider than a letter, and one with no room for a letter between its margins:
    // a page of each holds a few, and one.
    let narrow = OpenOptions::at_page(90.0, 120.0);
    let nothing = OpenOptions::at_page(60.0, 60.0);
    for (options, n) in [(&page, 4_000), (&narrow, 200), (&nothing, 40)] {
        for (name, text) in [
            ("one line", "x".repeat(n)),
            ("spaces", " ".repeat(n) + "x"),
            ("tabs", "\t".repeat(n / 8) + "x"),
            ("line ends", "\r\r\n\n".repeat(n / 4) + "x"),
            ("form feeds", "\u{C}".repeat(n / 40)),
            ("form feeds and blank lines", "\n\u{C}\r".repeat(n / 40)),
            ("backspaces", "ab\u{8}\u{8}\u{8}".repeat(n / 5)),
            (
                "a line struck over",
                "a".repeat(n / 2) + &"\u{8}".repeat(n) + "b",
            ),
            ("sequences left open", "\u{1B}[1;".repeat(n / 5)),
            ("one sequence", "\u{1B}[".to_owned() + &"1;".repeat(n / 2)),
            ("marks", "e".to_owned() + &"\u{301}".repeat(n)),
            ("joiners", "\u{200D}\u{FEFF}\u{AD}".repeat(n / 3)),
            ("embeddings", "\u{202E}a\u{2067}\u{05D0}".repeat(n / 4)),
            ("boxes", "\u{2550}\u{2588}\n".repeat(n / 3)),
            ("nothing", "\0".repeat(n)),
            ("no characters", "\u{FFFF}\u{FDD0}".repeat(n / 2)),
        ] {
            hold(name, text.into_bytes(), options);
        }
    }

    let text = "Name:\tGr\u{F6}\u{DF}e \u{2014} 3 \u{20AC}\r\n\u{250C}\u{2500}\u{2510}\n\
                N\u{8}NA\u{8}A \u{1B}[1mbold\u{1B}[0m\u{C}\u{5D0}\u{5D1} 12\u{2028}\
                \u{65E5}\u{672C} \u{1F642}\n";
    let wide = |order: fn(u16) -> [u8; 2]| -> Vec<u8> {
        let units = std::iter::once(0xFEFF).chain(text.encode_utf16());
        units.flat_map(order).collect()
    };
    let texts = [
        text.as_bytes().to_vec(),
        wide(u16::to_le_bytes),
        wide(u16::to_be_bytes),
        b"Caf\xE9 \x84Zur Post\x93 \x96 3 \x80\r\n\tand so on\x0C".to_vec(),
    ];
    let mut rng = Rng(0x504C_4149_4E54_4558);
    for case in 0..sweep(400) {
        let mutated = mutate(&texts[case % texts.len()], &mut rng);
        if mutated.is_empty() {
            continue;
        }
        let options = if case % 5 == 0 { &narrow } else { &page };
        hold(&format!("plain text case {case}"), mutated, options);
    }
}

/// A mail (`mail.rs`) is read as far as it can be: messages whose header, boundaries,
/// codings and names were damaged open as documents that hold, or are no mail, and those
/// that lean on one thing its reader does cost no more than they are long.
#[cfg(feature = "mail")]
#[test]
fn damaged_mails_open_or_are_none() {
    use tinker_pdf::{ArchiveRefusal, OpenError, OpenOptions};
    struct Guard<'a>(&'a str);
    impl Drop for Guard<'_> {
        fn drop(&mut self) {
            if std::thread::panicking() {
                eprintln!("the mail of {}", self.0);
            }
        }
    }
    let none = OpenError::UnsupportedArchive(ArchiveRefusal::NotAMail);
    let hold = |label: &str, bytes: Vec<u8>| {
        let _guard = Guard(label);
        let document = match Document::open_mail(bytes, &OpenOptions::default()) {
            Ok(document) => synthesised(label, document),
            Err(refused) => {
                assert_eq!(refused, none);
                return false;
            }
        };
        let page = document.page(0).expect("a page");
        let _ = page.text();
        let _ = page.render(&RenderOptions {
            scale: 0.25,
            ..RenderOptions::default()
        });
        for file in document.attachments() {
            let stream = file.stream.expect("its bytes are in the document");
            assert!(document.embedded_file_data(stream).is_ok(), "{label}");
            assert!(!file.filename.contains(['/', '\\', '\0']), "{label}");
        }
        true
    };

    let n = 20_000;
    for (name, mail) in [
        ("fields", "To: a\n".repeat(n / 6)),
        ("folded lines", "To: a\n".to_owned() + &" b\n".repeat(n / 3)),
        (
            "words that begin",
            "To: ".to_owned() + &"=?a?b? ".repeat(n / 7) + "?=",
        ),
        (
            "words that end",
            "To: ".to_owned() + &"=?utf-8?q?a?= ".repeat(n / 14),
        ),
        (
            "words of no text",
            "To: ".to_owned() + &"=?a?q??=".repeat(n / 8),
        ),
        ("quotes", "To: ".to_owned() + &"\"\\\"".repeat(n / 3)),
        ("comments", "Content-Type: ".to_owned() + &"(".repeat(n)),
        (
            "parameters",
            "Content-Type: a/b; ".to_owned() + &"name*9=x;".repeat(n / 9),
        ),
        (
            "pieces",
            "Content-Type: a/b".to_owned()
                + &(0..n / 12)
                    .map(|at| format!("; name*{at}*=%41"))
                    .collect::<String>(),
        ),
        (
            "boundaries",
            "Content-Type: multipart/x; boundary=b\n\n".to_owned() + &"--b\n".repeat(n / 4),
        ),
        (
            "parts in parts",
            "Content-Type: multipart/x; boundary=b\n\n--b\n".repeat(n / 45),
        ),
        (
            "messages in messages",
            "Content-Type: message/rfc822\n\n".repeat(n / 30) + "a: b\n\nc",
        ),
        (
            "quotations",
            "Content-Type: text/plain; format=flowed\n\n".to_owned() + &">a\n>>b\n".repeat(n / 7),
        ),
        (
            "escapes",
            "Content-Transfer-Encoding: quoted-printable\n\n".to_owned() + &"=\n=4".repeat(n / 4),
        ),
        (
            "parts that are asked for",
            "Content-Type: text/html\n\n".to_owned() + &"<img src=cid:a>".repeat(n / 60),
        ),
    ] {
        assert!(hold(name, mail.into_bytes()), "{name}");
    }

    let mail = b"From: =?utf-8?Q?A=C3=A9?= <a@example.org>\r\nTo: \"b, c\" <b@example.org>\r\n\
          Subject: =?iso-8859-1?B?6WE=?= x\r\nContent-Type: multipart/mixed; boundary=\"=_b\"\r\n\r\n\
          --=_b\r\nContent-Type: multipart/alternative; boundary=c\r\n\r\n--c\r\n\r\nplain\r\n--c\r\n\
          Content-Type: text/html; charset=windows-1252\r\n\
          Content-Transfer-Encoding: quoted-printable\r\n\r\n\
          <style>p=7Bmargin:1em}</style><p>caf=E9<img src=3D\"cid:a@b\">=\r\n\r\n--c--\r\n--=_b\r\n\
          Content-Type: image/gif; name=a.gif\r\nContent-ID: <a@b>\r\n\
          Content-Transfer-Encoding: base64\r\n\r\n\
          R0lGODlhAQABAIAAAP8AAAAAACwAAAAAAQABAAACAkQBADs=\r\n--=_b\r\n\
          Content-Disposition: attachment; filename*0*=utf-8''%C3%A9%2F;\r\n filename*1=\"b.txt\"\r\n\
          \r\n\x00\xFFbytes\r\n--=_b\r\nContent-Type: message/rfc822\r\n\r\nSubject: d\r\n\
          Content-Type: text/plain; format=flowed\r\n\r\n> one \r\n> two\r\n--=_b--\r\n";
    let mut rng = Rng(0x4D41_494C_5F46_5A5A);
    let (mut opened, count) = (0, sweep(800));
    for case in 0..count {
        opened += usize::from(hold(&format!("mail case {case}"), mutate(mail, &mut rng)));
    }
    assert!(2 * opened > count, "{opened} of {count} opened");
}
