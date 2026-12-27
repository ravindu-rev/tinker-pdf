//! The font group: ISO 14289-1 7.21 and ISO 14289-2 8.4.5.
//!
//! # One rule, two standards
//!
//! Most of what ISO 14289 asks of a font, ISO 19005 asks too, and the PDF/A
//! font group in `crate::pdfa::fonts` already answers it over the fonts a
//! page draws with at a visible rendering mode. So this group **runs that
//! group** — milestone 2 of `docs/design/pdfua.md` — and re-numbers what it
//! finds by the PDF/UA clause that asks the same question, kind by kind, in
//! [`ua_clause_of`]. A kind with no PDF/UA clause is dropped rather than
//! reported under the nearest number: a subset tag's spelling, a program
//! under the wrong `/FontFile` key, a program this build's parser refuses,
//! and part 1's prohibition on `/Differences` are ISO 19005's sentences and
//! none of veraPDF's published PDF/UA rules states them.
//!
//! The PDF/A group is run under a part 2, level U flavour, which is the
//! reading the two standards share: the Unicode rule runs (it is level A and
//! U's in ISO 19005, and every PDF/UA file's in ISO 14289), and part 1's
//! `/Differences` prohibition does not. Its four `/ToUnicode` exemptions are
//! a superset of ISO 14289-1 7.21.7's four — it also admits a font naming
//! `StandardEncoding` and two more character collections — so a font it
//! reports is one 7.21.7 reports too; the converse is staged.
//!
//! # What is new here
//!
//! One rule no ISO 19005 group runs: the values a drawn code's `/ToUnicode`
//! maps to. The encoding-CMap rules (embedded unless predefined, `/WMode`
//! agreeing with the program, no reference outside Table 118, the collection
//! the CIDFont's) arrived here first and are the PDF/A group's now, under
//! the reading ISO 19005-2 and ISO 14289 share
//! (`crate::pdfa::fonts::CMapReading::TABLE_118`).
//!
//! # Which clause numbers
//!
//! veraPDF's published rules (`PDFUA-1.xml`, `PDFUA-2.xml`, read as data at
//! `veraPDF-validation-profiles` `070d39f`, and the wiki's statements of the
//! same rules at `109b482`).

use tinker_pdf_cos::{CosDocument, Dict, ObjRef, Resolve};

use super::{clauses, UaClauses, UaPart, UaRaw};
use crate::judged::{Judging, UnreachedPart};
use crate::pdfa::codes::{Codes, DrawnCodes};
use crate::pdfa::FindingKind;
use crate::pdfa::{Flavour, Level, Machinery, Part, RuleGroup};

/// How many `/ToUnicode` findings one font contributes.
const MAX_VALUE_FINDINGS: usize = 8;

/// What asking what a code maps to counts of what the rule may read.
const MAPPED: usize = 16;

/// The PDF/A reading the PDF/A font group is run under, for the reason the
/// module doc gives.
const SHARED_READING: Flavour = Flavour {
    part: Part::Two,
    level: Some(Level::U),
};

/// Runs the font group.
pub(super) fn rules(
    doc: &std::sync::Arc<CosDocument>,
    machinery: &Machinery,
    _part: UaPart,
    judging: &Judging<'_>,
    out: &mut Vec<UaRaw>,
) {
    if !machinery.reach(RuleGroup::Fonts) {
        return;
    }

    let mut shared = Vec::new();
    crate::pdfa::fonts::run(doc, Some(SHARED_READING), judging, &mut shared);
    for raw in shared {
        if let Some(rule) = ua_clause_of(&raw.kind) {
            out.push(UaRaw {
                rule,
                object: raw.object,
                kind: raw.kind,
            });
        }
    }

    // Every code that is drawn, by the font it is drawn with, of those that have
    // a `/ToUnicode` stream: the rule has nothing to judge in another.
    //
    // **At any rendering mode**, unlike the font group's own usage scan: the
    // `/ToUnicode` value rule is about text extraction, not about painting, and
    // veraPDF's statement of 7.21.7-2 says the requirement holds "regardless of
    // their rendering mode usage". Invisible OCR text is exactly the text a
    // screen reader reads.
    let is_judged = |dict: &Dict| to_unicode_of(doc, dict).is_some();
    let drawn = DrawnCodes::of(doc, judging, |_| true, is_judged);
    judging.begin();
    drawn.each(doc, |_, dict, at, codes| {
        if judging.looks() {
            unicode_values(doc, dict, at, codes, judging, out);
        }
        if judging.is_spent() {
            judging.miss(UnreachedPart::Fonts, None, Some(at));
        }
    });
}

/// The PDF/UA clause that asks what a font finding says, or `None` for a
/// finding no published PDF/UA rule states.
pub(super) fn ua_clause_of(kind: &FindingKind) -> Option<UaClauses> {
    Some(match kind {
        FindingKind::FontNotEmbedded { .. } => clauses::FONT_EMBEDDING,
        FindingKind::CidToGidMapMalformed { .. } => clauses::CID_TO_GID,
        FindingKind::EncodingNotStandard { .. } | FindingKind::SymbolicFontHasEncoding => {
            clauses::TRUETYPE_ENCODINGS
        }
        FindingKind::ToUnicodeMissing | FindingKind::ToUnicodeValueForbidden { .. } => {
            clauses::UNICODE_MAPPING
        }
        FindingKind::CMapNotEmbedded { .. }
        | FindingKind::CMapWritingModeMismatch { .. }
        | FindingKind::CMapReferenceNotStandard { .. } => clauses::CMAPS,
        FindingKind::CidSystemInfoMismatch { .. } => clauses::CID_SYSTEM_INFO,
        FindingKind::GlyphWidthInconsistent { .. } => clauses::FONT_WIDTHS,
        _ => return None,
    })
}

/// The font's `/ToUnicode` stream, when it has one.
fn to_unicode_of(doc: &CosDocument, font: &Dict) -> Option<ObjRef> {
    doc.stream_named(font.get(doc.intern(b"ToUnicode"))?)
}

/// ISO 14289-1 7.21.7, second sentence, as veraPDF's 7.21.7-2 states it:
/// "The Unicode values specified in the ToUnicode CMap shall all be greater
/// than zero (0), but not equal to either U+FEFF or U+FFFE." Judged over the
/// codes a page draws, which is the object veraPDF's rule is stated over —
/// a `/ToUnicode` may carry entries for codes nothing shows.
fn unicode_values(
    doc: &CosDocument,
    font: &Dict,
    at: ObjRef,
    codes: &Codes,
    judging: &Judging<'_>,
    out: &mut Vec<UaRaw>,
) {
    let to_unicode = to_unicode_of(doc, font);
    let Some(bytes) = to_unicode.and_then(|stream| judging.decoded(doc, stream, None)) else {
        return;
    };
    let cmap = tinker_pdf_font::cmap::parse(&bytes);
    let mut reported = 0usize;
    for code in codes.iter() {
        if reported >= MAX_VALUE_FINDINGS || !judging.takes(MAPPED) {
            return;
        }
        let Some(text) = cmap.to_unicode_string(code) else {
            continue;
        };
        if let Some(bad) = text
            .chars()
            .find(|c| matches!(*c, '\u{0}' | '\u{FEFF}' | '\u{FFFE}'))
        {
            reported += 1;
            out.push(UaRaw {
                rule: clauses::UNICODE_MAPPING,
                object: Some(at),
                kind: FindingKind::ToUnicodeValueForbidden {
                    code,
                    value: u32::from(bad),
                },
            });
        }
    }
}
