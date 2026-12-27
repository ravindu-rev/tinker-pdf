//! What a document's glyphs read as by their outlines, font by font, and the
//! correction that has the fonts state it (`docs/design/glyph-matching.md`,
//! "Writing the correction").
//!
//! Feature documentation: `docs/features/content-and-text.md`, "A glyph read
//! by its outline".

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use tinker_pdf_cos::{
    font as cos_font, CosDocument, Dict, DocumentEditor, Name, ObjRef, Resolve, ToUnicodeAdded,
    ToUnicodeError,
};

use crate::glyph_match::{locked, Lookups, OutlineMatching, Steps, MAX_MATCH_STEPS};
use crate::resources::{drawn_otherwise, read_font, Operation};
use crate::{fonts, subset, Parallelism};

/// The most steps the look-ups of a whole document take between them, and the
/// most one correction takes to find what its fonts state: what sixty-four
/// readings of a page may.
const MAX_DOCUMENT_STEPS: u64 = 64 * MAX_MATCH_STEPS;

/// How many codes are kept of a document before no further font of it is
/// read.
const MAX_KEPT_CODES: usize = 1 << 19;

/// The most codes of a font whose text is looked for to find what it states:
/// every code of two bytes.
const MAX_STATED_CODES: usize = 1 << 16;

/// What a document's glyphs read as by their outlines, by font:
/// [`Document::outline_matches`]'s answer, for a caller to look over, and to
/// change, before [`write_matched_to_unicode`] writes it.
///
/// [`Document::outline_matches`]: crate::Document::outline_matches
///
/// What a document's glyphs were found to be, for somebody to put right before it is written:
///
/// ```
/// # use tinker_pdf::{write_matched_to_unicode, Document, DocumentBuilder, FontMetrics, Glyph};
/// # use tinker_pdf::OutlineMatches;
/// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/colour.ttf");
/// # let face = std::fs::read(path)?;
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_cid_font(b"F", b"Two", &face);
/// # builder.add_page(200.0, 100.0, |page| {
/// #     page.glyphs(b"F", 24.0, 20.0, 40.0, &[Glyph { id: 1, text: "A" }]);
/// # });
/// # let mut editor = Document::open(builder.finish())?.editor();
/// # editor.remove_entry("/Root/Pages/Kids/0/Resources/Font/F/ToUnicode")?;
/// # let faces = vec![FontMetrics::from_bytes(face)?];
/// # let document = Document::open(editor.save(&Default::default()))?.with_known_faces(faces);
/// let mut matches: OutlineMatches = document.outline_matches();
/// assert!(matches.whole && matches.direct.is_empty());
/// // It is drawn as an A, and is a Greek one in this book.
/// for text in matches.fonts.values_mut().flat_map(|font| font.texts.values_mut()) {
///     assert_eq!(text, "A");
///     *text = "\u{391}".to_string();
/// }
/// let mut editor = document.editor();
/// write_matched_to_unicode(&mut editor, &matches);
/// let document = Document::open(editor.save(&Default::default()))?;
/// assert_eq!(document.pages()[0].text().plain_text().trim(), "\u{391}");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OutlineMatches {
    /// Each font object a glyph of which was matched, and what its codes
    /// read as.
    pub fonts: BTreeMap<ObjRef, MatchedFont>,
    /// The `/BaseFont` of each font that embeds its program, shows a code the
    /// document states no text for and is written into a resource dictionary
    /// itself: no reference names it, so no correction can be written to it,
    /// and none of its glyphs is among `fonts`.
    pub direct: BTreeSet<String>,
    /// Whether every glyph the document shows and states no text for was
    /// looked up among every known one. `false` where a bound cut the reading
    /// short, and a code may be unread, or it or its font not here, for that
    /// alone; and of a document that is locked, nothing of which reads.
    pub whole: bool,
}

/// What the codes a document shows of one font, and states no text for, read
/// as by the outlines of the glyphs they select.
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, FontMetrics, Glyph, MatchedFont};
/// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/colour.ttf");
/// # let face = std::fs::read(path)?;
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_cid_font(b"F", b"Two", &face);
/// # builder.add_page(200.0, 100.0, |page| {
/// #     page.glyphs(b"F", 24.0, 20.0, 40.0, &[1, 3].map(|id| Glyph { id, text: "A" }));
/// # });
/// # let mut editor = Document::open(builder.finish())?.editor();
/// # editor.remove_entry("/Root/Pages/Kids/0/Resources/Font/F/ToUnicode")?;
/// # let faces = vec![FontMetrics::from_bytes(face)?];
/// # let document = Document::open(editor.save(&Default::default()))?.with_known_faces(faces);
/// // Of two glyphs one is known, and the other is a shape that no letter has.
/// let matches = document.outline_matches();
/// let font: &MatchedFont = matches.fonts.values().next().ok_or("nothing was read")?;
/// assert_eq!(font.texts.values().collect::<Vec<_>>(), ["A"]);
/// assert_eq!(font.unread.len(), 1);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MatchedFont {
    /// The codes whose glyph a known one draws, and the text it stands for.
    pub texts: BTreeMap<u32, String>,
    /// The codes no text was found for: those whose glyph no known one draws,
    /// or several that stand for different text do, and those that select no
    /// glyph.
    pub unread: BTreeSet<u32>,
}

/// What [`write_matched_to_unicode`] did with one font.
///
/// ```
/// # use tinker_pdf::{write_matched_to_unicode, CorrectionOutcome, Document, DocumentBuilder};
/// # use tinker_pdf::{FontMetrics, Glyph};
/// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/colour.ttf");
/// # let face = std::fs::read(path)?;
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_cid_font(b"F", b"Two", &face);
/// # builder.add_page(200.0, 100.0, |page| {
/// #     page.glyphs(b"F", 24.0, 20.0, 40.0, &[Glyph { id: 1, text: "A" }]);
/// # });
/// # let mut editor = Document::open(builder.finish())?.editor();
/// # editor.remove_entry("/Root/Pages/Kids/0/Resources/Font/F/ToUnicode")?;
/// # let faces = vec![FontMetrics::from_bytes(face)?];
/// # let document = Document::open(editor.save(&Default::default()))?.with_known_faces(faces);
/// # let mut editor = document.editor();
/// // How many codes of a document have a text now, and had none.
/// let outcomes = write_matched_to_unicode(&mut editor, &document.outline_matches());
/// let stated = outcomes.values().map(|outcome| match outcome {
///     CorrectionOutcome::Stated { added, .. } => added.len(),
///     _ => 0,
/// });
/// assert_eq!(stated.sum::<usize>(), 1);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum CorrectionOutcome {
    /// The font's `/ToUnicode` states the text of the codes `added`, beside
    /// all the text the font stated before. Where there are none, nothing was
    /// written. A matched code whose text the font states already keeps the
    /// text it has, and is in neither, and so is one a caller gave an empty
    /// text.
    Stated {
        /// The codes whose text the font states now and did not before.
        added: BTreeSet<u32>,
        /// The matched codes the font states no text for still: one that no
        /// string of the font can show, and one whose text would have this
        /// engine draw another glyph for it, since it may choose a simple
        /// font's glyph by its code's text.
        left_out: BTreeSet<u32>,
    },
    /// Nothing was written, for the document says what the font's codes are
    /// without a `/ToUnicode`: it is a composite font under a predefined CMap
    /// other than the two identity ones, or of a published character
    /// collection, whose map gives them their text (9.10.2). A reader that
    /// finds a `/ToUnicode` need not ask for that text, so one that stated
    /// the matched codes would take the others' from it.
    OfCollection,
    /// Nothing was written, for the object is not a font the matches could
    /// have been made in: no font of the document as the editor has it, a
    /// composite one whose encoding does not read, or one that embeds no
    /// program this engine reads.
    NotRead,
    /// Nothing was written, for the font would state more than one
    /// `/ToUnicode` is written with ([`ToUnicodeError::TooLarge`]), or finding
    /// what it states, after the fonts before it, is more than one correction
    /// does.
    TooLarge,
}

impl OutlineMatches {
    /// What the glyphs `doc` shows are among those `known` holds of it.
    pub(crate) fn of(doc: &Arc<CosDocument>, known: &Arc<OutlineMatching>) -> OutlineMatches {
        // What a locked document's fonts say would not hold of it once a
        // password is given.
        if locked(doc) {
            return OutlineMatches::default();
        }
        let known = &Lookups::of(known, doc);
        let op = Operation::new(None).reporting_no_glyphs();
        let shown = subset::collect(doc, &op, Parallelism::Serial, true);
        let name = |bytes: &Vec<u8>| String::from_utf8_lossy(bytes).into_owned();
        let mut found = OutlineMatches {
            fonts: BTreeMap::new(),
            direct: shown.direct_unstated.iter().map(name).collect(),
            whole: shown.overflow.is_empty(),
        };
        let steps = Steps::most(MAX_DOCUMENT_STEPS);
        let mut kept = 0;
        for (&font, codes) in &shown.codes {
            if kept >= MAX_KEPT_CODES || steps.spent() {
                found.whole = false;
                break;
            }
            let Some((read, whole)) = read_font(doc, &op, font, codes, known, &steps) else {
                continue;
            };
            found.whole &= whole;
            if !read.texts.is_empty() {
                kept += read.texts.len() + read.unread.len();
                found.fonts.insert(font, read);
            }
        }
        found
    }
}

/// Writes what `matches` reads into the fonts of the document `editor`
/// edits, so that a reader of the file it saves reads the text with no
/// matching: each font's `/ToUnicode` (9.10.3) states the text of the codes
/// it had none for ([`DocumentEditor::add_to_unicode`]). Says what became of
/// each font.
///
/// The matches are [`Document::outline_matches`]'s of the same document, as
/// they came or as a caller left them: what they say is written, a text the
/// caller put in place of a match's or beside it among it, and a font the
/// caller took out is left as it is.
///
/// Nothing a page draws changes, and no text the document states is lost:
/// what a font states stays as it states it, and [`CorrectionOutcome`] says
/// which codes, and which fonts, were left for that. A code no match read
/// ([`MatchedFont::unread`]) is stated by nothing still, and a reader that
/// guessed at it where the font had no `/ToUnicode` may not where it has one:
/// a caller that knows its text puts it among the matched ones.
///
/// ```
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// use tinker_pdf::{write_matched_to_unicode, Document, WriteOptions};
/// # use tinker_pdf::{DocumentBuilder, FontMetrics, Glyph};
/// # let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/colour.ttf");
/// # let face = std::fs::read(path)?;
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_cid_font(b"F", b"Two", &face);
/// # builder.add_page(200.0, 100.0, |page| {
/// #     page.glyphs(b"F", 24.0, 20.0, 40.0, &[Glyph { id: 1, text: "A" }]);
/// # });
/// # let mut editor = Document::open(builder.finish())?.editor();
/// # editor.remove_entry("/Root/Pages/Kids/0/Resources/Font/F/ToUnicode")?;
/// # let faces = vec![FontMetrics::from_bytes(face)?];
/// # let document = Document::open(editor.save(&WriteOptions::default()))?;
/// # let document = document.with_known_faces(faces);
/// // A page that shows an A, and does not say that it is one.
/// let text = |document: &Document| document.pages()[0].text().plain_text();
/// assert_ne!(text(&document).trim(), "A");
/// let matches = document.outline_matches();
/// let mut editor = document.editor();
/// assert_eq!(write_matched_to_unicode(&mut editor, &matches).len(), 1);
/// let corrected = Document::open(editor.save(&WriteOptions::default()))?;
/// assert_eq!(text(&corrected).trim(), "A");
/// # Ok(())
/// # }
/// ```
///
/// [`Document::outline_matches`]: crate::Document::outline_matches
pub fn write_matched_to_unicode(
    editor: &mut DocumentEditor,
    matches: &OutlineMatches,
) -> BTreeMap<ObjRef, CorrectionOutcome> {
    let _entry = editor.enter("outline_matches::write_matched_to_unicode");
    let mut outcomes = BTreeMap::new();
    if matches.fonts.is_empty() {
        return outcomes;
    }
    // The document as the editor has it. One that cannot be built is the
    // editor's own update failing to reopen, a defect and no property of the
    // input; no font of it reads.
    let view = editor.view().ok();
    let op = Operation::new(None).reporting_no_glyphs();
    let steps = Steps::most(MAX_DOCUMENT_STEPS);
    for (&font, matched) in &matches.fonts {
        let outcome = view
            .as_ref()
            .and_then(|view| correct(editor, view, &op, font, matched, &steps))
            .unwrap_or(CorrectionOutcome::NotRead);
        outcomes.insert(font, outcome);
    }
    outcomes
}

/// Has the font `font` state what `matched` says of its codes; `view` is the
/// document `editor` edits, as it has it, whose programs `op` reads. `None`
/// where the font, or the program it embeds, does not read.
fn correct(
    editor: &mut DocumentEditor,
    view: &Arc<CosDocument>,
    op: &Operation,
    font: ObjRef,
    matched: &MatchedFont,
    steps: &Steps,
) -> Option<CorrectionOutcome> {
    if steps.spent() {
        return Some(CorrectionOutcome::TooLarge);
    }
    let object = Resolve::get(&**view, font).ok()?;
    let dict = object.as_dict()?;
    let read = cos_font::read(view, dict);
    read.program()?;
    if states_by_collection(view, dict, &read) {
        return Some(CorrectionOutcome::OfCollection);
    }
    // Each code the font may state the text of, a simple one's 256 among
    // them, is looked up in its CMaps, by the trial and by the correction.
    let stated = 0x100 + read.to_unicode_codes(MAX_STATED_CODES).len() + matched.texts.len();
    steps.take(read.lookup_steps().saturating_mul(2 * stated as u64));
    if steps.spent() {
        return Some(CorrectionOutcome::TooLarge);
    }

    let refused = |refused| match refused {
        ToUnicodeError::TooLarge => Some(CorrectionOutcome::TooLarge),
        _ => None,
    };
    // The font as it would be, written by an editor of its own, so that
    // nothing is undone in the caller's.
    let mut trial = DocumentEditor::new(Arc::clone(view));
    let tried = match trial.add_to_unicode(font, &matched.texts) {
        Ok(tried) => tried,
        Err(error) => return refused(error),
    };
    let object = Resolve::get(&trial, font).ok()?;
    let after = cos_font::read_in(&trial, object.as_dict()?);
    let mut left_out = drawn_otherwise(view, op, font, &after, &tried.added, steps)?;
    if steps.spent() {
        return Some(CorrectionOutcome::TooLarge);
    }
    let mut texts = matched.texts.clone();
    texts.retain(|code, _| !left_out.contains(code));
    match editor.add_to_unicode(font, &texts) {
        Ok(ToUnicodeAdded { added, undefined }) => {
            left_out.extend(undefined);
            Some(CorrectionOutcome::Stated { added, left_out })
        }
        Err(error) => refused(error),
    }
}

/// Whether the document states the text of a font's codes by the map of a
/// published character collection (9.10.2): `read`, of the dictionary `dict`,
/// is a composite font under a predefined CMap that is not an identity one,
/// or its descendant is of such a collection.
fn states_by_collection(doc: &CosDocument, dict: &Dict, read: &cos_font::Font) -> bool {
    if read.kind() != cos_font::FontKind::Type0 {
        return false;
    }
    let encoding = doc.resolve_key(dict, Name::ENCODING);
    let predefined = encoding
        .as_name()
        .and_then(|name| doc.name_bytes(name))
        .is_some_and(|name| ![&b"Identity-H"[..], b"Identity-V"].contains(&name.as_ref()));
    // A name no CMap has leaves the font without an encoding.
    (predefined && read.has_encoding_cmap())
        || read.character_collection().is_some_and(|named| {
            fonts::published_collection(named.registry.as_bytes(), named.ordering.as_bytes())
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A document of one font: `font` its dictionary as object 3, whose
    /// descendant, object 4, is of the collection `registry`-`ordering`, with
    /// an embedded CMap as object 5.
    fn document(font: &str, registry: &str, ordering: &str) -> CosDocument {
        let cmap = "begincmap\n1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n\
                    1 begincidrange\n<0000> <FFFF> 0\nendcidrange\nendcmap\n";
        let bytes = format!(
            "%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
             2 0 obj\n<< /Type /Pages /Count 0 /Kids [] >>\nendobj\n\
             3 0 obj\n<< /Type /Font {font} /BaseFont /F >>\nendobj\n\
             4 0 obj\n<< /Type /Font /Subtype /CIDFontType2 /BaseFont /F /CIDSystemInfo \
             << /Registry ({registry}) /Ordering ({ordering}) /Supplement 0 >> >>\nendobj\n\
             5 0 obj\n<< /Type /CMap /CMapName /Own /Length {} >>\nstream\n{cmap}endstream\n\
             endobj\ntrailer\n<< /Size 6 /Root 1 0 R >>\n%%EOF\n",
            cmap.len()
        );
        CosDocument::open(bytes.into_bytes()).expect("it opens")
    }

    /// **A font of a published collection has its text from the collection**
    /// (9.10.2, FT-35.5): a composite one whose descendant is of one, whatever
    /// CMap it is under, and one under a predefined CMap that is not an
    /// identity one, whatever its descendant says; and no other: not one of a
    /// collection of the file's own, nor one of a published name in another
    /// registry, nor one under a name no CMap has, nor a simple font.
    #[test]
    fn a_published_collection_states_a_fonts_text() {
        let composite = |encoding: &str| {
            format!("/Subtype /Type0 /Encoding {encoding} /DescendantFonts [4 0 R]")
        };
        for (font, registry, ordering, stated) in [
            (composite("/Identity-H"), "Adobe", "Identity", false),
            (composite("5 0 R"), "Adobe", "Identity", false),
            (composite("/NoSuchCMap-H"), "Adobe", "Identity", false),
            (composite("/Identity-H"), "Other", "Japan1", false),
            (composite("/Identity-H"), "Adobe", "Japan1", true),
            (composite("/Identity-V"), "Adobe", "KR", true),
            (composite("5 0 R"), "Adobe", "Korea1", true),
            (composite("/90ms-RKSJ-H"), "Adobe", "Identity", true),
            (composite("/UniGB-UTF16-V"), "Adobe", "GB1", true),
            ("/Subtype /TrueType".to_owned(), "Adobe", "Japan1", false),
        ] {
            let doc = document(&font, registry, ordering);
            let object = doc.get(ObjRef::new(3, 0)).expect("the font reads");
            let dict = object.as_dict().expect("a dictionary");
            let read = cos_font::read(&doc, dict);
            assert_eq!(
                states_by_collection(&doc, dict, &read),
                stated,
                "{font}, {registry}-{ordering}"
            );
        }
    }
}
