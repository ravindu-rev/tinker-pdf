//! Unicode's `text-rendering-tests`, run as a conformance suite.
//!
//! `unicode-org/text-rendering-tests` is the other bar
//! `docs/design/shaping.md` names, beside aots: **real fonts** with the glyphs
//! and the positions a correct implementation must produce, written into the
//! fixture as SVG. Ruling 13 is what makes it admissible — the expected output
//! is inside the fixture, put there by the people who publish the tests — and
//! the fixtures are committed here verbatim rather than distilled, so nothing
//! stands between what upstream wrote and what this file asserts.
//!
//! # The measurement model, and where it comes from
//!
//! Upstream's `check.py` renders each case at **1000 pixels per em** and
//! compares the `<use>` elements of the expected SVG against the observed one,
//! with `maxDelta=1.0`. Each `<use>` is one glyph: `x` is the pen position
//! plus the glyph's own horizontal offset, `y` is its vertical offset, and
//! `xlink:href` names a `<symbol>` whose id is `<testcase>.<glyph name>`.
//!
//! Two details of that model are not obvious and both are taken from
//! upstream's own harnesses rather than guessed:
//!
//! - **A symbol with an empty path, and every `<use>` pointing at it, is
//!   dropped before the comparison.** `check.py`'s `normalize_svg` does it to
//!   both sides. In this corpus it is the space of GSUB-1, which is why that
//!   case expects two glyphs from three characters.
//! - **Positions are in a thousandth of an em**, so a face whose `unitsPerEm`
//!   is not 1000 — several here are 2048 — has its design units scaled. The
//!   scaling is integer: `units * 1000 / upem`, rounded half away from zero,
//!   which is the same arithmetic `docs/design/shaping.md` says a consumer
//!   does and never a float in this crate. It is **not** the same arithmetic
//!   upstream does, and [`WITHIN_TOLERANCE`] is where the difference is
//!   accounted for.
//!
//! # What runs, and what does not
//!
//! The milestones of `docs/design/shaping.md` graded here:
//!
//! - milestone 2 on the CMAP, GSUB and GPOS sections;
//! - milestone 4 on the Arabic-script ones, of which this corpus has exactly
//!   one — SHARAN-1, six words of Urdu set in Nasta‘līq;
//! - milestone 5 on the sixteen Brahmic ones, SHBALI, SHKNDA and SHLANA,
//!   eleven of them whole and five short by exactly the cases the vendored
//!   face cannot produce, which the owner's ruling keeps counted (H-146);
//! - *AAT shaping*'s on the forty-one `MORX` sections, each a face built for
//!   Apple's layout, carrying a `morx` and no `GSUB` or `GPOS`, whose chain
//!   `Shaper::shape` runs.
//!
//! Sixty-eight of the seventy-one sections run; the three that do not are
//! declined **by name and with their reason** in
//! [`the_sections_this_milestone_declines`], because a section that quietly
//! did not run reads exactly like a section that passed. Two need what no row
//! here builds, and `MORT-1`'s table is a stated non-goal of *AAT shaping*.
//! Four of the sixty-eight hold crash tests alone — `GSUB-3`, `MORX-24`,
//! `MORX-34` and `MORX-36` — and are run by tests of their own. Which of the
//! rest reproduce every case, and how many cases each one gets, is
//! [`PASSING`] — **read that before believing any other number in this
//! file**, and [`every_section_this_crate_claims_is_whole`] is what stops the
//! two claims blurring into each other.
//!
//! SHARAN-1 is the only section whose direction is not left to right, and it
//! is therefore the only one that exercises [`shaped`]'s reordering — and the
//! only evidence in the repository that a right-to-left run's *glyphs* are
//! right rather than only its levels.
//!
//! # The counts, in aots's discipline
//!
//! `tests/aots.rs` asserts per lookup type a pair — cases, and *discriminating*
//! cases, the second counting only those whose expected output differs from
//! what the implementation under test would produce with nothing switched on.
//! The same pair is asserted here per section, against a run of the same text
//! through the same `cmap` with **no lookups at all**. A section whose
//! discriminating count is zero is a section that would still be green with
//! the shaper deleted.

use std::collections::BTreeMap;
use std::path::PathBuf;

use tinker_pdf_font::{base_char, base_glyph_name, glyph_name_to_char, BaseEncoding, Cff, Sfnt};
use tinker_pdf_shape::bidi::{BaseDirection, Paragraph};
use tinker_pdf_shape::shape::{itemize, Shaper};

/// The pixels-per-em `check.py` renders every case at, and therefore the unit
/// every number in a fixture is in.
const PPEM: i32 = 1000;

/// The seventy-one sections of the corpus vendored here, and what each one is
/// for: the twenty-nine the OpenType Layout tables and the shapers are graded
/// on, then the forty-two AAT sections, titled as upstream titles them.
const SECTIONS: &[(&str, &str)] = &[
    ("CMAP-1", "Ideographic Variation Sequences"),
    ("CMAP-2", "Unicode Variation Selectors"),
    ("CMAP-3", "MacOS Turkish Encoding"),
    ("CMAP-4", "Many-to-one range mappings"),
    ("GSUB-1", "Space Isn't Nothing"),
    (
        "GSUB-2",
        "Chaining Contextual Substitution for Ethiopic Numerals",
    ),
    ("GSUB-3", "Substituting a Billion Laughs"),
    ("GPOS-1", "Pair Adjustment Positioning"),
    ("GPOS-2", "Coverage in Pair Adjustment Positioning"),
    ("GPOS-3", "Mark-to-Base Attachment for Ethiopic Diacritics"),
    ("GPOS-4", "Mark-to-Mark Attachment for Stacked Accents"),
    ("GPOS-5", "Glyph Positioning for Variable Fonts"),
    ("SHARAN-1", "Nasta\u{2018}l\u{12B}q"),
    ("SHBALI-1", "Balinese"),
    ("SHBALI-2", "Balinese"),
    ("SHBALI-3", "Balinese"),
    ("SHKNDA-1", "Kannada"),
    ("SHKNDA-2", "Kannada"),
    ("SHKNDA-3", "Kannada"),
    ("SHLANA-1", "Tham"),
    ("SHLANA-2", "Tham"),
    ("SHLANA-3", "Tham"),
    ("SHLANA-4", "Tham"),
    ("SHLANA-5", "Tham"),
    ("SHLANA-6", "Tham"),
    ("SHLANA-7", "Tham"),
    ("SHLANA-8", "Tham"),
    ("SHLANA-9", "Tham"),
    ("SHLANA-10", "Tham"),
    ("MORX-1", "Non-Contextual Glyph Substitution"),
    ("MORX-2", "Rearrangement"),
    ("MORX-3", "Rearrangment without Marking"),
    ("MORX-4", "Empty Rearrangement"),
    ("MORX-5", "Rearrangement underflow"),
    ("MORX-6", "Re-Re-Re-Rearrangements"),
    ("MORX-7", "Unstarted Rearrangement"),
    ("MORX-8", "Rearrangement State Machine"),
    ("MORX-9", "\u{201C}Out of Bounds\u{201D} Rearrangement"),
    ("MORX-10", "\u{201C}End of Text\u{201D} Rearrangement"),
    (
        "MORX-11",
        "\u{201C}End of Text\u{201D} Rearrangement with MarkLast Flag",
    ),
    ("MORX-12", "Rearrangement with DontAdvance Flag"),
    ("MORX-13", "Rearrangement with DontAdvance and MarkLast"),
    ("MORX-14", "Rearrangement Loop"),
    ("MORX-16", "Rearrangement with DontAdvance and MarkFirst"),
    ("MORX-17", "Rearrangement with DontAdvance at End of Text"),
    ("MORX-18", "Contextual Glyph Substitution"),
    ("MORX-19", "Contextual Glyph Substitution without Marking"),
    ("MORX-20", "Contextual Glyph Substitution at End of Text"),
    ("MORX-21", "Contextual Glyph Substitution with SetMark"),
    (
        "MORX-22",
        "Contextual Glyph Substitution with MarkIndex and CurrentIndex",
    ),
    (
        "MORX-23",
        "Contextual Glyph Substitution with CurrentIndex and DontAdvance",
    ),
    ("MORX-24", "Contextual Glyph Subsitution Forever"),
    ("MORX-25", "State Machine for Contextual Glyph Substitution"),
    (
        "MORX-26",
        "Another State Machine for Contextual Glyph Substitution",
    ),
    ("MORX-27", "Ligature Substitution"),
    ("MORX-28", "Ligature Substitution with Unmarked Glyphs"),
    ("MORX-29", "Insertion"),
    ("MORX-30", "Multiple Insertions Without Resetting Mark"),
    ("MORX-31", "Insertion With SetMark On Same Transition"),
    ("MORX-32", "Insertion At Mark Without SetMark"),
    ("MORX-33", "Twice the Fun"),
    ("MORX-34", "Inserting a Billion Laughs"),
    ("MORX-35", "Insertion with DontAdvance"),
    ("MORX-36", "Insertion forever"),
    ("MORX-37", "Processing in Layout/Physical Order"),
    ("MORX-38", "Processing in Logical Order"),
    ("MORX-39", "Processing in Reverse Layout/Physical Order"),
    ("MORX-40", "Processing in Reverse Logical Order"),
    ("MORX-41", "Ligature Substitution Under-/Overflow"),
    ("MORX-42", "Glyph Metamorphosis Subtable Types"),
    ("MORT-1", "Glyph Metamorphosis Subtable Types"),
];

/// Why the `mort` section is declined, for good.
const MORT: &str = "the face carries `mort`, the table `morx` extends, which \
     `docs/design/shaping.md` names a non-goal of *AAT shaping*: a face \
     carrying `mort` and no `morx` is shaped by its `cmap` and `hmtx` alone and \
     every run names it by `Warning::TableNotRun`, so the section is declined \
     for good rather than until a step";

/// The sections this crate does not run, each with the reason, and each
/// reason a thing somebody could go and fix, or, for `MORT-1`, a non-goal
/// stated where the design states it.
const DECLINED: &[(&str, &str)] = &[
    (
        "CMAP-3",
        "the face's only `cmap` subtable is (platform 1, encoding 0, language \
         18) format 0, a *byte* map in the MacOS Turkish encoding. \
         `tinker_pdf_font::Sfnt::glyph_for_char` no longer hands a Macintosh \
         subtable the Unicode scalar value above U+007F — it returns `None`, \
         so a caller can fall back instead of drawing a wrong glyph — but the \
         section still needs the mapping itself. Apple's TURKISH.TXT carries a \
         warranty disclaimer and no redistribution grant, so it has no SPDX \
         identifier `deny.toml` allows and `cargo xtask vendor` would refuse \
         it; `docs/features/fonts.md` records that as a limit",
    ),
    (
        "GPOS-5",
        "the anchors are in an Item Variation Store and the case names a \
         `wght` axis position. `docs/design/shaping.md` lists variation-aware \
         shaping under **Non-goals**: `fvar`/`avar`/`HVAR` deltas applied to \
         GPOS values are deferred until a corpus document demands them \
         (ruling 3)",
    ),
    ("MORT-1", MORT),
];

/// Per section: how many cases it holds, and how many of those are
/// discriminating.
///
/// **Read the second number.** A section reached only by cases that the
/// unshaped run already satisfies is a section whose implementation could be
/// deleted with this file still green.
///
/// `GSUB-3` is absent because its one case is `expected-no-crash` and states
/// no glyphs at all; it is run by
/// [`the_billion_laughs_face_stops_rather_than_growing`]. So are `MORX-24`,
/// `MORX-34` and `MORX-36`, whose cases are all crash tests, run by
/// [`the_aat_attacks_stop_rather_than_growing_or_looping`] with the crash
/// tests of `MORX-14` and `MORX-41`, which the counts here leave out.
const EXPECTED: &[(&str, usize, usize)] = &[
    ("CMAP-1", 4, 3),
    ("CMAP-2", 2, 1),
    ("CMAP-4", 4, 0),
    ("GPOS-1", 19, 19),
    ("GPOS-2", 3, 1),
    ("GPOS-3", 4, 3),
    ("GPOS-4", 4, 4),
    ("GSUB-1", 1, 1),
    ("GSUB-2", 11, 6),
    ("MORX-1", 1, 1),
    ("MORX-10", 1, 1),
    ("MORX-11", 1, 1),
    ("MORX-12", 3, 3),
    ("MORX-13", 1, 1),
    ("MORX-14", 1, 1),
    ("MORX-16", 1, 1),
    ("MORX-17", 1, 1),
    ("MORX-18", 4, 3),
    ("MORX-19", 2, 2),
    ("MORX-2", 16, 15),
    ("MORX-20", 7, 5),
    ("MORX-21", 1, 1),
    ("MORX-22", 1, 1),
    ("MORX-23", 1, 1),
    ("MORX-25", 9, 4),
    ("MORX-26", 2, 1),
    ("MORX-27", 3, 3),
    ("MORX-28", 5, 5),
    ("MORX-29", 4, 4),
    ("MORX-3", 16, 0),
    ("MORX-30", 4, 4),
    ("MORX-31", 8, 8),
    ("MORX-32", 4, 4),
    ("MORX-33", 3, 2),
    ("MORX-35", 2, 2),
    ("MORX-37", 4, 3),
    ("MORX-38", 4, 3),
    ("MORX-39", 4, 3),
    ("MORX-4", 15, 11),
    ("MORX-40", 4, 3),
    ("MORX-41", 2, 2),
    ("MORX-42", 1, 1),
    ("MORX-5", 25, 0),
    ("MORX-6", 1, 1),
    ("MORX-7", 1, 1),
    ("MORX-8", 3, 2),
    ("MORX-9", 1, 1),
    ("SHARAN-1", 6, 6),
    ("SHBALI-1", 22, 22),
    ("SHBALI-2", 12, 12),
    ("SHBALI-3", 9, 9),
    ("SHKNDA-1", 34, 34),
    ("SHKNDA-2", 16, 16),
    ("SHKNDA-3", 31, 31),
    ("SHLANA-1", 52, 41),
    ("SHLANA-10", 47, 45),
    ("SHLANA-2", 37, 35),
    ("SHLANA-3", 13, 12),
    ("SHLANA-4", 3, 2),
    ("SHLANA-5", 13, 13),
    ("SHLANA-6", 7, 7),
    ("SHLANA-7", 18, 18),
    ("SHLANA-8", 13, 12),
    ("SHLANA-9", 6, 3),
];

/// One `<td class="expected">` of a fixture.
struct Case {
    id: String,
    font: String,
    render: String,
    /// Present only on GPOS-5, and the reason that section is declined.
    variation: Option<String>,
    /// The glyphs the fixture says a correct implementation produces:
    /// `(glyph name, x, y)` at 1000 units per em, with the empty-outline
    /// entries `check.py` drops already dropped.
    expected: Vec<(String, i32, i32)>,
    no_crash: bool,
}

fn fixture(section: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("data/text-rendering-tests/testcases")
        .join(format!("{section}.html"));
    std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{} could not be read: {error}", path.display()))
}

fn font_bytes(name: &str) -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("data/text-rendering-tests/fonts")
        .join(name);
    std::fs::read(&path)
        .unwrap_or_else(|error| panic!("{} could not be read: {error}", path.display()))
}

/// The value of one attribute of an XML start tag.
fn attribute(tag: &str, name: &str) -> Option<String> {
    let needle = format!("{name}=\"");
    let at = tag.find(&needle)? + needle.len();
    let rest = &tag[at..];
    let end = rest.find('"')?;
    Some(unescape(&rest[..end]))
}

/// The five XML entities and the numeric character references, which
/// `GPOS-4`'s `ft:render` uses to write combining marks.
fn unescape(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        let Some(end) = rest[at..].find(';') else {
            out.push_str(&rest[at..]);
            return out;
        };
        let entity = &rest[at + 1..at + end];
        match entity {
            "amp" => out.push('&'),
            "lt" => out.push('<'),
            "gt" => out.push('>'),
            "quot" => out.push('"'),
            "apos" => out.push('\''),
            hex if hex.starts_with("#x") || hex.starts_with("#X") => {
                let code = u32::from_str_radix(&hex[2..], 16).expect("a character reference");
                out.push(char::from_u32(code).expect("a character"));
            }
            decimal if decimal.starts_with('#') => {
                let code: u32 = decimal[1..].parse().expect("a character reference");
                out.push(char::from_u32(code).expect("a character"));
            }
            other => panic!("unknown XML entity &{other};"),
        }
        rest = &rest[at + end + 1..];
    }
    out.push_str(rest);
    out
}

/// Every case in one section's fixture.
fn parse(section: &str) -> Vec<Case> {
    let text = fixture(section);
    let mut out = Vec::new();
    for (marker, no_crash) in [
        ("class=\"expected\"", false),
        ("class=\"expected-no-crash\"", true),
    ] {
        let mut rest = text.as_str();
        while let Some(at) = rest.find(marker) {
            rest = &rest[at..];
            let end = rest.find('>').expect("an unterminated tag");
            let tag = &rest[..end];
            let body_end = rest.find("</td>").unwrap_or(rest.len());
            let body = &rest[end..body_end];
            let id = attribute(tag, "ft:id").expect("every case has an id");
            let font = attribute(tag, "ft:font").expect("every case names a font");
            let render = attribute(tag, "ft:render").unwrap_or_default();
            let variation = attribute(tag, "ft:var");
            out.push(Case {
                id,
                font,
                render,
                variation,
                expected: uses(body),
                no_crash,
            });
            rest = &rest[end..];
        }
    }
    out.sort_by_key(|case| numeric_id(&case.id));
    out
}

/// `GPOS-1/10` sorts after `GPOS-1/9`, which a string comparison does not do.
fn numeric_id(id: &str) -> (String, u32) {
    match id.split_once('/') {
        Some((section, n)) => (section.to_string(), n.parse().unwrap_or(0)),
        None => (id.to_string(), 0),
    }
}

/// The `<use>` elements of one case's SVG, with the empty-outline ones
/// dropped exactly as `check.py`'s `normalize_svg` drops them.
fn uses(body: &str) -> Vec<(String, i32, i32)> {
    // Which symbols have no outline at all.
    let mut empty: Vec<String> = Vec::new();
    let mut rest = body;
    while let Some(at) = rest.find("<symbol ") {
        rest = &rest[at..];
        let end = rest.find("</symbol>").unwrap_or(rest.len());
        let symbol = &rest[..end];
        let id = attribute(symbol, "id").expect("a symbol has an id");
        // Read `d` off the `<path>` rather than off the `<symbol>`, because
        // `id="` contains `d="` and an attribute search that started at the
        // symbol tag would find the id every time.
        let outline = symbol
            .find("<path ")
            .and_then(|at| attribute(&symbol[at..], "d"))
            .unwrap_or_default();
        if outline.trim().is_empty() {
            empty.push(id);
        }
        rest = &rest[end.min(rest.len())..];
        if rest.starts_with("</symbol>") {
            rest = &rest["</symbol>".len()..];
        }
    }

    let mut out = Vec::new();
    let mut rest = body;
    while let Some(at) = rest.find("<use ") {
        rest = &rest[at..];
        let end = rest.find("/>").map_or(rest.len(), |e| e + 2);
        let tag = &rest[..end];
        let href = attribute(tag, "xlink:href").expect("a use has an href");
        let id = href.trim_start_matches('#').to_string();
        if !empty.contains(&id) {
            let name = id
                .split_once('.')
                .map_or(id.clone(), |(_, n)| n.to_string());
            let x: i32 = attribute(tag, "x")
                .expect("a use has an x")
                .parse()
                .expect("a number");
            let y: i32 = attribute(tag, "y")
                .expect("a use has a y")
                .parse()
                .expect("a number");
            out.push((name, x, y));
        }
        rest = &rest[end..];
    }
    out
}

/// `units * 1000 / upem`, rounded half away from zero, in integers.
///
/// `check.py` compares with a tolerance of one unit, which this does not use:
/// every case here is asserted exactly, so a rounding rule that drifted would
/// be a failure rather than an allowance.
fn scale(units: i32, upem: u16) -> i32 {
    let upem = i32::from(upem);
    let magnitude = units.abs().saturating_mul(PPEM).saturating_add(upem / 2) / upem;
    if units < 0 {
        -magnitude
    } else {
        magnitude
    }
}

/// The glyph a fixture's name refers to, resolved **through the face**.
///
/// The fixture states a name and this crate produces an index, so one of the
/// two has to be turned into the other, and it is done in the direction that
/// uses only what the face itself says:
///
/// 1. `gid<N>` is upstream's own fallback for a face with no names, and means
///    the index outright;
/// 2. a CFF face carries its names in the charset, which
///    `tinker_pdf_font::Cff::gid_for_name` reads;
/// 3. a `post` table names a face's glyphs, and `Sfnt::glyph_for_name` reads
///    every version of it: the names a version 2.0 face invented — `a.alt`,
///    `uni1373.init`, `Aogonek` — as the table's own strings, and the
///    standard Macintosh names — `u`, `J`, `period`, `aacute` — by their index
///    in the 258-entry order Apple's TrueType Reference Manual gives, which
///    `tinker-pdf-font` transcribes rather than this file;
/// 4. and a name the face's `post` table does not give is turned back into a
///    character and the character looked up in the face's own `cmap`, using
///    the Adobe Glyph List and then ISO 32000-1 Annex D's four base encodings,
///    both of which `tinker-pdf-font` already carries.
///
/// A name none of these resolves is a failure and not a skip; see
/// [`every_expected_glyph_name_resolves`].
fn glyph_named(face: &Sfnt<'_>, cff: Option<&Cff<'_>>, name: &str) -> Option<u16> {
    if let Some(index) = name.strip_prefix("gid") {
        if let Ok(index) = index.parse::<u16>() {
            return Some(index);
        }
    }
    if let Some(glyph) = cff.and_then(|cff| cff.gid_for_name(name)) {
        return Some(glyph);
    }
    if let Some(glyph) = face.glyph_for_name(name) {
        return Some(glyph);
    }
    if let Some(glyph) = glyph_name_to_char(name).and_then(|c| face.glyph_for_char(c)) {
        return Some(glyph);
    }
    for encoding in [
        BaseEncoding::MacRoman,
        BaseEncoding::WinAnsi,
        BaseEncoding::Standard,
        BaseEncoding::PdfDoc,
    ] {
        for code in 0..=u8::MAX {
            if base_glyph_name(encoding, code) != Some(name) {
                continue;
            }
            if let Some(glyph) = base_char(encoding, code).and_then(|c| face.glyph_for_char(c)) {
                return Some(glyph);
            }
        }
    }
    None
}

/// Whether a glyph draws anything.
///
/// `check.py`'s `normalize_svg` drops a `<symbol>` with an empty path and
/// every `<use>` pointing at it, from the expected side *and* the observed
/// one. [`uses`] does the first; this does the second, so that GSUB-1's space
/// — a real glyph with a real advance and no outline — leaves both lists the
/// same length.
fn has_outline(face: &Sfnt<'_>, cff: Option<&Cff<'_>>, glyph: u16) -> bool {
    if let Some(cff) = cff {
        return cff
            .outline(glyph)
            .is_some_and(|outline| !outline.is_empty());
    }
    tinker_pdf_font::glyf::outline(face, glyph).is_some_and(|outline| !outline.is_empty())
}

/// What one case's text shapes to: `(glyph, x, y)` in the fixture's units.
///
/// # Visual order, and where it comes from
///
/// A fixture's `<use>` elements are in the order the glyphs are drawn, left to
/// right, because that is what a renderer emits. This crate shapes and returns
/// **logical** order, whichever way a run reads, so the two are joined here by
/// the same two steps `docs/design/shaping.md` puts in a consumer: UAX #9's
/// rule L2 orders the runs, through [`tinker_pdf_shape::bidi::reorder`], and a
/// right-to-left run's glyphs are then walked backwards.
///
/// This is the only place in the suite where direction is read at all, and it
/// is the reason SHARAN-1 is the first section that can fail for a reason that
/// is not about `GSUB` or `GPOS`.
fn shaped(face: &Sfnt<'_>, cff: Option<&Cff<'_>>, text: &str) -> Vec<(u16, i32, i32)> {
    // `Auto` rather than a fixed direction: upstream's harness derives the
    // direction from the script, and P2/P3 is this crate's way of saying the
    // same thing.
    let paragraph = Paragraph::new(text, BaseDirection::Auto);
    let shaper = Shaper::new(face);
    let runs = itemize(text, &paragraph);
    let shaped: Vec<_> = runs.iter().map(|run| shaper.shape(text, run)).collect();
    let levels: Vec<_> = runs.iter().map(|run| run.level).collect();

    let mut out = Vec::new();
    let mut pen = 0i32;
    for index in tinker_pdf_shape::bidi::reorder(&levels) {
        let Some(run) = shaped.get(index) else {
            continue;
        };
        let glyphs: Vec<_> = if run.direction().is_forward() {
            run.glyphs().to_vec()
        } else {
            run.glyphs().iter().rev().copied().collect()
        };
        for glyph in glyphs {
            if has_outline(face, cff, glyph.glyph) {
                out.push((
                    glyph.glyph,
                    scale(pen.saturating_add(glyph.x_offset), face.units_per_em),
                    scale(glyph.y_offset, face.units_per_em),
                ));
            }
            pen = pen.saturating_add(glyph.x_advance);
        }
    }
    out
}

/// What an implementation with **no shaper at all** produces: one `cmap`
/// lookup per character, one `hmtx` advance each, nothing else.
///
/// This is the baseline the discriminating half of the counts is measured
/// against, and it is deliberately naiver than
/// [`Shaper::with_features`] with an empty feature list: it does not resolve
/// variation sequences, does not drop an ignorable character, and does not
/// zero a mark's advance. A case whose expected output this already satisfies
/// is a case that would pass with everything in `src/shape.rs` deleted.
fn naive(face: &Sfnt<'_>, text: &str) -> Vec<(u16, i32, i32)> {
    let mut out = Vec::new();
    let mut pen = 0i32;
    for c in text.chars() {
        let glyph = face.glyph_for_char(c).unwrap_or(0);
        out.push((glyph, scale(pen, face.units_per_em), 0));
        pen = pen.saturating_add(i32::from(face.advance(glyph).unwrap_or(0)));
    }
    out
}

fn runnable() -> Vec<(&'static str, Vec<Case>)> {
    SECTIONS
        .iter()
        .filter(|(section, _)| !DECLINED.iter().any(|(d, _)| d == section))
        .map(|(section, _)| (*section, parse(section)))
        .collect()
}

#[test]
fn the_corpus_is_the_one_that_was_vendored() {
    for (section, title) in SECTIONS {
        let text = fixture(section);
        assert!(
            text.contains(&format!("id=\"{section}\"")),
            "{section}.html does not identify itself"
        );
        // The titles carry typographic punctuation upstream, so the assertion
        // is on the longest plain word of each rather than on the whole line.
        let word = title
            .split(|c: char| !c.is_ascii_alphanumeric())
            .max_by_key(|w| w.len())
            .unwrap_or(title);
        assert!(
            text.contains(word),
            "{section}.html does not look like {title}"
        );
    }
    assert_eq!(SECTIONS.len(), 71, "the corpus changed size");
    // The AAT sections *AAT shaping* names: `MORX-1` to `MORX-42`, there
    // being no `MORX-15` at the vendored commit, and `MORT-1`.
    let aat: Vec<&str> = SECTIONS
        .iter()
        .map(|(section, _)| *section)
        .filter(|section| section.starts_with("MORX-") || section.starts_with("MORT-"))
        .collect();
    let mut named: Vec<String> = (1..=42)
        .filter(|n| *n != 15)
        .map(|n| format!("MORX-{n}"))
        .collect();
    named.push("MORT-1".to_string());
    assert_eq!(aat, named, "the AAT sections changed");
    // And it assigns none to `kerx` or `trak`: no face the corpus vendors
    // carries either, so no section waits on them, declined or run.
    let mut fonts: Vec<String> = SECTIONS
        .iter()
        .flat_map(|(section, _)| parse(section).into_iter().map(|case| case.font))
        .collect();
    fonts.sort();
    fonts.dedup();
    assert!(!fonts.is_empty(), "the corpus names its faces");
    for font in &fonts {
        let bytes = font_bytes(font);
        let face = Sfnt::parse(&bytes).expect("a fixture font is a valid sfnt");
        for tag in [*b"kerx", *b"trak"] {
            assert!(
                face.table(u32::from_be_bytes(tag)).is_none(),
                "{font} carries {}",
                String::from_utf8_lossy(&tag)
            );
        }
    }
}

/// The expected glyph *names* this repository cannot turn into indices, by
/// name, so that the weakening is a list and not an absence.
///
/// A name here would still be position-checked; only the identity of the
/// glyph would go unchecked for it. There is none: every expected name
/// resolves, `GPOS-1/15`'s `aacute`, a standard Macintosh `post` name outside
/// ISO 32000-1 Annex D's four base encodings and outside the Adobe Glyph
/// List's algorithmic forms, through the 258-entry Macintosh glyph order
/// `Sfnt::glyph_for_name` reads a `post` table with.
const UNRESOLVABLE: &[(&str, &str)] = &[];

/// Every coordinate in the whole corpus that this crate does not reproduce
/// **exactly**, by case, glyph and axis, with the amount.
///
/// # Upstream allows one unit, and this is the list of where it is spent
///
/// `check.py` compares with `maxDelta=1.0`. Milestone 2 could assert exactly
/// instead and did, and said so; milestone 4 cannot, and the reason is not a
/// defect in either side.
///
/// Upstream's numbers come out of a pipeline that scales **every quantity
/// separately** into thousandths of an em and rounds each — every advance,
/// every anchor — and then adds. This crate's arithmetic is exact integers in
/// font design units all the way to the end, where one division rounds once;
/// ruling 4 is why, and it is the whole reason the output is bit-identical on
/// four targets. The two disagree by at most one unit, and only where a sum of
/// separately-rounded halves lands on the other side of a boundary from the
/// rounded sum.
///
/// It is checkable rather than asserted. `SHARAN-1/6`'s seventh glyph is a
/// mark whose base sits at 1234 design units and whose anchor difference is
/// −807. Exactly: `1234 − 807 = 427`, and `427 × 1000 ÷ 2048` rounds to
/// **208**. Separately: `1234` scales to `603` and `−807` scales to `−394`,
/// and `603 − 394` is **209**, which is what the fixture says. Neither is a
/// mistake; they are two roundings of `208.4961`.
///
/// So the tolerance is upstream's own, and what is asserted instead is this
/// list. A coordinate that drifts by two units is a failure, a *new*
/// coordinate that drifts by one is a failure, and the count below moving is a
/// failure. What can no longer be claimed is that every number matches to the
/// unit, and that is stated here rather than absorbed into a tolerance nobody
/// counts.
const WITHIN_TOLERANCE: &[(&str, usize, char, i32)] = &[
    ("SHARAN-1/5", 6, 'x', -1),
    ("SHARAN-1/6", 6, 'y', -1),
    // And a fourth Kannada row, arriving with the reph move for the same
    // reason: `SHKNDA-2/12`'s third glyph sits at 2367 + 919 design units,
    // which is 1604.996 thousandths of an em. Upstream scales and rounds the
    // two advances separately and gets 1156 + 449 = 1605; this crate adds
    // first and rounds once, and gets 1604.
    ("SHKNDA-2/12", 2, 'x', -1),
    // The three Kannada rows arrived with the per-plan mark widths, and they
    // are the same one-unit rounding difference the other three are: upstream
    // scales and rounds every advance separately, this crate stays in integer
    // design units to the end and rounds once. A spacing matra's advance is
    // now part of that sum, so three more places can differ by one.
    ("SHKNDA-3/8", 2, 'x', -1),
    ("SHKNDA-3/12", 2, 'x', -1),
    ("SHKNDA-3/27", 2, 'x', -1),
    ("SHLANA-6/6", 5, 'x', -1),
];

/// The tolerance `check.py` applies to every comparison it makes.
const MAX_DELTA: i32 = 1;

/// How many of each section's cases this crate reproduces.
///
/// # Read this table before believing anything else in this file
///
/// For every section milestones 1 to 4 are graded on, every `MORX` section
/// *AAT shaping* is, and eleven of the sixteen Brahmic sections milestone 5
/// is, the number here **is** the section's case count, and
/// [`every_section_this_crate_claims_is_whole`] asserts that separately, from
/// [`WHOLE`], so it cannot drift. Those sections pass outright.
///
/// The other five Brahmic sections — `SHLANA-1`, `SHLANA-2`, `SHLANA-7`,
/// `SHLANA-8` and `SHLANA-10` — are short by exactly the twenty-one cases
/// [`TRIAGE`] holds, every one a case the vendored face cannot produce. The
/// owner's ruling keeps such a case counted, in `TRIAGE` and in this table's
/// shortfall, rather than declining it (H-146), and that is how milestone 5's
/// exit in `docs/design/shaping.md`, *"every text-rendering-tests USE
/// section, counted"*, is met: every Brahmic section runs, and
/// [`every_section_this_crate_claims_is_whole`] counts each one whole or
/// short by its `TRIAGE` rows alone.
///
/// So the number is a ratchet. It may go up, and every increase moves a row
/// here in the commit that earned it. It may not go down.
///
/// # What the Brahmic numbers rest on
///
/// - **The reordering insertion point.** A pre-base vowel goes in front of the
///   whole conjunct rather than in front of the consonant it attaches to,
///   which is what `SHBALI-2/1` expects.
/// - **The reordering permutation is computed over the glyphs**, through the
///   category each one carries from its character, so it holds in the
///   clusters where substitution has changed their number.
/// - **Canonical decomposition**, of the Brahmic characters that have one.
///   `U+1B40 BALINESE VOWEL SIGN TALING TEDUNG` is `Left_And_Right` — drawn on
///   *both* sides of its consonant — and its left half only becomes something
///   that can be moved once the character is `U+1B3E` (`Left`) and `U+1B35`
///   (`Right`).
/// - **Canonical ordering**, after the decomposition, so a run reaches the
///   cluster model in NFD wherever the face draws every part. The eight cases
///   typed out of that order pass as typed
///   ([`the_cases_typed_out_of_canonical_order_keep_their_rows`]).
/// - **Two pre-base characters in one syllable stay reversed**, as
///   `SHLANA-6/2` and `SHLANA-6/4` expect; keeping their typed order costs
///   three cases.
/// - **A Brahmic run keeps the advance the face gave a spacing matra**, whose
///   cumulative `hmtx` sum `SHKNDA-3`'s positions are.
/// - **The OpenType Indic model shapes Kannada** (`crate::indic`): its
///   initial reordering puts a matra next to its base before the presentation
///   features run, as `SHKNDA-2` wants and Tai Tham's plan does not, so the
///   three Kannada sections are whole.
///
/// # What the shortfall is
///
/// [`TRIAGE`] itemises it, and all of it is Tai Tham's face's:
///
/// - **`GSUB`, fifteen**, over `SHLANA-10` (nine), `SHLANA-2` (three),
///   `SHLANA-8` (two) and `SHLANA-7` (one): one glyph, gid311, the vendored
///   face cannot produce from these texts.
/// - **Positioning, six**, five in `x` and one in `y`: a mark the fixtures
///   draw unattached, which the face's own `GPOS` attaches.
/// - **Reordering, none.** Wherever the glyphs are right, so is their
///   sequence.
const PASSING: &[(&str, usize)] = &[
    ("CMAP-1", 4),
    ("CMAP-2", 2),
    ("GPOS-1", 19),
    ("GPOS-2", 3),
    ("GPOS-3", 4),
    ("GPOS-4", 4),
    ("GSUB-1", 1),
    ("GSUB-2", 11),
    ("SHARAN-1", 6),
    ("SHBALI-1", 22),
    ("SHBALI-2", 12),
    ("SHBALI-3", 9),
    ("SHKNDA-1", 34),
    ("SHKNDA-2", 16),
    ("SHKNDA-3", 31),
    ("SHLANA-1", 51),
    ("SHLANA-2", 32),
    ("SHLANA-3", 13),
    ("SHLANA-4", 3),
    ("SHLANA-5", 13),
    ("SHLANA-6", 7),
    ("SHLANA-7", 17),
    ("SHLANA-8", 11),
    ("SHLANA-9", 6),
    ("SHLANA-10", 35),
    // *AAT shaping*'s sections, each whole: every one of its glyph cases.
    ("MORX-1", 1),
    ("MORX-2", 16),
    ("MORX-3", 16),
    ("MORX-4", 15),
    ("MORX-5", 25),
    ("MORX-6", 1),
    ("MORX-7", 1),
    ("MORX-8", 3),
    ("MORX-9", 1),
    ("MORX-10", 1),
    ("MORX-11", 1),
    ("MORX-12", 3),
    ("MORX-13", 1),
    ("MORX-14", 1),
    ("MORX-16", 1),
    ("MORX-17", 1),
    ("MORX-18", 4),
    ("MORX-19", 2),
    ("MORX-20", 7),
    ("MORX-21", 1),
    ("MORX-22", 1),
    ("MORX-23", 1),
    ("MORX-25", 9),
    ("MORX-26", 2),
    ("MORX-27", 3),
    ("MORX-28", 5),
    ("MORX-29", 4),
    ("MORX-30", 4),
    ("MORX-31", 8),
    ("MORX-32", 4),
    ("MORX-33", 3),
    ("MORX-35", 2),
    ("MORX-37", 4),
    ("MORX-38", 4),
    ("MORX-39", 4),
    ("MORX-40", 4),
    ("MORX-41", 2),
    ("MORX-42", 1),
];

/// The sections that must pass **whole**: every section [`PASSING`] lists of
/// which this crate reproduces every case, eleven Brahmic ones among them, so
/// that a Brahmic section short by what the vendored face cannot produce is
/// never mistaken for a whole one, and a whole one never falls unseen.
const WHOLE: &[&str] = &[
    "CMAP-1", "CMAP-2", "GPOS-1", "GPOS-2", "GPOS-3", "GPOS-4", "GSUB-1", "GSUB-2", "SHARAN-1",
    "SHBALI-1", "SHBALI-2", "SHBALI-3", "SHKNDA-1", "SHKNDA-2", "SHKNDA-3", "SHLANA-3", "SHLANA-4",
    "SHLANA-5", "SHLANA-6", "SHLANA-9", "MORX-1", "MORX-2", "MORX-3", "MORX-4", "MORX-5", "MORX-6",
    "MORX-7", "MORX-8", "MORX-9", "MORX-10", "MORX-11", "MORX-12", "MORX-13", "MORX-14", "MORX-16",
    "MORX-17", "MORX-18", "MORX-19", "MORX-20", "MORX-21", "MORX-22", "MORX-23", "MORX-25",
    "MORX-26", "MORX-27", "MORX-28", "MORX-29", "MORX-30", "MORX-31", "MORX-32", "MORX-33",
    "MORX-35", "MORX-37", "MORX-38", "MORX-39", "MORX-40", "MORX-41", "MORX-42",
];

/// Which one thing is wrong with a case this crate does not reproduce.
///
/// # Why a verdict and not the diff
///
/// A failing case already prints an expected list and an observed one, and
/// reading a pair of forty-element lists is exactly how *"the Indic shaper's
/// base-finding"* stood as the written diagnosis of `SHKNDA-2` and `SHKNDA-3`
/// through two milestones while the actual cause was a mark advance. The
/// distinction below is what settles that in one run rather than in an
/// afternoon: a section that is every-case [`Wrong::Advance`] has had every
/// lookup fire correctly and only the pen is wrong, and no amount of work on
/// `GSUB` will move it.
///
/// Each verdict names a different part of the shaper, and they are checked in
/// this order because each is only meaningful once the one before it is ruled
/// out — comparing `x` between two different glyphs says nothing.
///
/// 1. [`Wrong::Set`] — not the glyphs expected. A feature did not fire, one
///    fired that should not have, or one fired over the wrong span: `GSUB`,
///    the stage order in `USE_GSUB_STAGES`, or the syllable mask.
/// 2. [`Wrong::Order`] — the same glyphs in a different sequence, which is
///    `universal::reorder` and the reordering pause and nothing else.
/// 3. [`Wrong::Advance`] — the right glyphs in the right order at the wrong
///    `x`: `hmtx`, the mark-width answer, or a `GPOS` adjustment.
/// 4. [`Wrong::Offset`] — the same at the wrong `y`, which is mark
///    attachment. Kept apart from `Advance` because it is a different table
///    and a different fix.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Wrong {
    Set,
    Order,
    Advance,
    Offset,
}

impl Wrong {
    const fn name(self) -> &'static str {
        match self {
            Wrong::Set => "set",
            Wrong::Order => "order",
            Wrong::Advance => "advance",
            Wrong::Offset => "offset",
        }
    }
}

/// The verdict for one case, from its observed and expected glyph lists.
///
/// An expected name [`UNRESOLVABLE`] lists has no index to compare, so it is
/// taken to match whatever stands in its place — the same allowance
/// [`every_runnable_case_produces_what_the_fixture_says`] makes, and for the
/// same reason.
fn verdict(ours: &[(u16, i32, i32)], expected: &[(Option<u16>, i32, i32)]) -> Wrong {
    let want: Vec<u16> = expected
        .iter()
        .enumerate()
        .map(|(n, (glyph, _, _))| glyph.or_else(|| ours.get(n).map(|g| g.0)).unwrap_or(0))
        .collect();
    let got: Vec<u16> = ours.iter().map(|glyph| glyph.0).collect();
    if got != want {
        let (mut sorted_got, mut sorted_want) = (got, want);
        sorted_got.sort_unstable();
        sorted_want.sort_unstable();
        return if sorted_got == sorted_want {
            Wrong::Order
        } else {
            Wrong::Set
        };
    }
    if ours
        .iter()
        .zip(expected)
        .any(|(ours, want)| (ours.2 - want.2).abs() > MAX_DELTA)
    {
        Wrong::Offset
    } else {
        Wrong::Advance
    }
}

/// Every case this crate does not reproduce, with the one thing wrong with it.
///
/// # This table is the shortfall, itemised
///
/// [`PASSING`] says *how many* cases each section reproduces; this says what
/// is wrong with each one that it does not. It is asserted as an exact set for
/// the same reason `PASSING` is a ratchet: a row that changes verdict is a
/// finding, and a row that vanishes is progress that has to be claimed in the
/// commit that earned it. Every row is one the owner's ruling keeps (H-146,
/// below), and [`every_section_this_crate_claims_is_whole`] counts each
/// Brahmic section short by its rows here and by nothing else.
///
/// # What it says, measured and not expected
///
/// Twenty-one rows, all Tai Tham's: **15 `set`, 5 `advance`, 1 `offset`**,
/// and no `order`.
///
/// - **The residue is mostly `GSUB`.** Fifteen of twenty-one are the wrong
///   glyphs, not the wrong places, and they are one glyph (below).
/// - **Kannada has no row.** A Kannada matra has to be next to its base before
///   the presentation features run, and Tai Tham wants the opposite order for
///   the same shape; no Unicode property separates the two, and the engine the
///   script belongs to does. The OpenType Indic model shapes Kannada
///   (`crate::indic`) and puts the matra there, and the Universal Shaping
///   Engine's plan, which Tai Tham keeps, does not: `universal::reorder`
///   records the price the single model put on the same move.
/// - **No row is `order`.** Wherever the glyphs are right, so is their
///   sequence.
/// - **Five `advance` and one `offset`** are all in Tai Tham, one or two to a
///   section, and they are one mechanism: a mark the fixture draws
///   unattached, which the face's own `GPOS` attaches (*The six positions*,
///   below).
///
/// # Tai Tham's residue is one glyph, and it is not a feature that is missing
///
/// **Fifteen of the twenty-one are the same substitution not happening**:
/// `TestShapeLana`'s gid311 (`uni1A78`) is expected where this crate produces
/// gid314 (`uni1A7B`), the glyph `cmap` gives U+1A7B outright. `SHLANA-2/2`,
/// `/3`, `/4`; `SHLANA-7/17`; `SHLANA-8/5`, `/6`; and nine of `SHLANA-10`'s
/// twelve. **Ten of those differ in nothing else at all** — same glyph count,
/// same order, every position identical — so one substitution would close
/// nearly half of what is left.
///
/// Two explanations were tested and both are refuted, which is why this is
/// recorded rather than fixed:
///
/// - **Not a feature this crate fails to ask for.** The face declares exactly
///   `abvs blwf blws ccmp clig cv01 cv02 cv03 lann liga locl pref psts rlig
///   rphf ss01 ss02 ss03 ss17 ss18 ss19 ss97 ss98 ss99`. Requesting **all
///   twenty-four at once** through [`Shaper::with_features`] still produces
///   gid314. The language system's required feature is applied already, by
///   `LayoutTable::lookups_for_masked`.
/// - **Not a `cmap` difference.** The face has one subtable, `(3, 1)` format
///   4, and it reads monotonically across the whole Tai Tham block:
///   U+1A78 to gid311, U+1A7B to gid314, neighbours either side in step.
///
/// The third explanation is the face's own, and FT-08.1's trace
/// (`src/trace.rs`, read in `docs/design/shaping.md`'s *FT-08.1's causes, and
/// what closes each*) settles it: **the vendored face cannot produce gid311
/// from these texts.** No sequence of its lookups — under any script,
/// language system or feature, every alternate taken and every context set
/// aside — puts gid311 in a buffer that starts as any of the fifteen texts'
/// glyphs, while each fixture draws gid311's outline and not gid314's. The
/// face's only substitutions that make gid311 out of another glyph take
/// gid23, gid23 and gid46, or gid293, and none of those is derivable from
/// these texts. Where `SHLANA-2/3`'s order differs as well, it is the face's
/// `abvs` lookup 68 moving gid314 after the vowel that follows it, a rule
/// gid311 would not match.
///
/// # The six positions, which the face's `GPOS` cannot draw
///
/// `SHLANA-1/35`, `SHLANA-2/7`, `SHLANA-2/35`, `SHLANA-10/28` and
/// `SHLANA-10/29` are `advance` and `SHLANA-10/4` is `offset`, and the trace
/// finds one mechanism behind all six. Their glyphs and their order are the
/// fixture's. Each mark the fixture places elsewhere is where it is drawn
/// **unattached** — at the pen, with no offset — and each mark stacked on it
/// moves with it. The face's lookup 1 under `mark` is the only lookup that
/// attaches it to its base; it applies as ISO/IEC 14496-22 states, the mark
/// covered, the base the nearest glyph before it that is not a mark and
/// covered, no lookup flag; and no mark lookup of the face attaches the mark
/// where the fixture draws it. Each such syllable has a pre-base character
/// typed after another of its marks, but cases of the same shape attach in
/// their fixtures (`SHLANA-1/26`, `SHLANA-2/36`), so no rule the syllable's
/// shape states separates them. `SHLANA-10/28` is `SHLANA-10/29`'s text with a
/// `CGJ` typed in it, which stays inside its cluster and leaves after `GSUB`,
/// so the two are drawn alike ([`a_grapheme_joiner_changes_nothing_but_itself`]).
/// **No positioning change draws them**: the face's `GPOS`, applied as the
/// standard states, cannot draw the fixtures' positions.
///
/// # A case the face cannot produce stays here (H-146)
///
/// The owner's ruling on such a case is that **nothing is declined**: it
/// stays in this table, with the trace's reason beside it, and in
/// [`PASSING`]'s shortfall (`docs/rulings.md`, ruling 23, H-146). The fifteen
/// and the six are therefore neither closed nor set aside. Each keeps its
/// row, marked `H-146` beside it with what the trace found, and `SHLANA-1`,
/// `SHLANA-2`, `SHLANA-7`, `SHLANA-8` and `SHLANA-10` keep the cases they do
/// not reproduce in `PASSING`'s shortfall, so none of the five is claimed
/// whole ([`WHOLE`]). Nor is a position the face cannot draw spent from
/// upstream's tolerance: [`WITHIN_TOLERANCE`] holds one-unit rounding
/// differences of cases that agree, and none of the six.
const TRIAGE: &[(&str, Wrong)] = &[
    ("SHLANA-1/35", Wrong::Advance), // H-146: drawn unattached; the face's lookup 1 attaches it
    ("SHLANA-2/2", Wrong::Set),      // H-146: gid311 for U+1A7B, which the face cannot make
    // H-146: gid311 for U+1A7B, which the face cannot make; `abvs` lookup 68
    // moves gid314 after the vowel that follows it, which gid311 would not
    ("SHLANA-2/3", Wrong::Set),
    ("SHLANA-2/4", Wrong::Set), // H-146: gid311 for U+1A7B, which the face cannot make
    ("SHLANA-2/7", Wrong::Advance), // H-146: drawn unattached; the face's lookup 1 attaches it
    ("SHLANA-2/35", Wrong::Advance), // H-146: drawn unattached; the face's lookup 1 attaches it
    ("SHLANA-7/17", Wrong::Set), // H-146: gid311 for U+1A7B, which the face cannot make
    ("SHLANA-8/5", Wrong::Set), // H-146: gid311 for U+1A7B, which the face cannot make
    ("SHLANA-8/6", Wrong::Set), // H-146: gid311 for U+1A7B, which the face cannot make
    ("SHLANA-10/4", Wrong::Offset), // H-146: drawn unattached; the face's lookup 1 attaches it
    ("SHLANA-10/8", Wrong::Set), // H-146: gid311 for U+1A7B, which the face cannot make
    ("SHLANA-10/28", Wrong::Advance), // H-146: /29's text and a CGJ, drawn as /29 is
    ("SHLANA-10/29", Wrong::Advance), // H-146: drawn unattached; the face's lookup 1 attaches it
    ("SHLANA-10/30", Wrong::Set), // H-146: gid311 for U+1A7B, which the face cannot make
    ("SHLANA-10/38", Wrong::Set), // H-146: gid311 for U+1A7B, which the face cannot make
    ("SHLANA-10/39", Wrong::Set), // H-146: gid311 for U+1A7B, which the face cannot make
    ("SHLANA-10/40", Wrong::Set), // H-146: gid311 for U+1A7B, which the face cannot make
    ("SHLANA-10/42", Wrong::Set), // H-146: gid311 for U+1A7B, which the face cannot make
    ("SHLANA-10/45", Wrong::Set), // H-146: gid311 for U+1A7B, which the face cannot make
    ("SHLANA-10/46", Wrong::Set), // H-146: gid311 for U+1A7B, which the face cannot make
    ("SHLANA-10/47", Wrong::Set), // H-146: gid311 for U+1A7B, which the face cannot make
];

/// The cases this crate does not reproduce are exactly [`TRIAGE`]'s, each with
/// its verdict, and as many as [`PASSING`]'s shortfall: the twenty-one the
/// vendored face cannot produce (H-146), and no other. Switching the
/// OpenType Indic model off fails it, with `SHKNDA-2`'s cases among the
/// failing.
#[test]
fn every_failing_case_says_which_of_three_things_is_wrong() {
    let mut found: Vec<(String, Wrong)> = Vec::new();
    for (_, cases) in runnable() {
        for case in &cases {
            if case.no_crash {
                continue;
            }
            let bytes = font_bytes(&case.font);
            let face = Sfnt::parse(&bytes).expect("a fixture font is a valid sfnt");
            let cff = face
                .table(u32::from_be_bytes(*b"CFF "))
                .and_then(Cff::parse);
            let expected: Vec<(Option<u16>, i32, i32)> = case
                .expected
                .iter()
                .map(|(name, x, y)| (glyph_named(&face, cff.as_ref(), name), *x, *y))
                .collect();
            let ours = shaped(&face, cff.as_ref(), &case.render);
            let agrees = ours.len() == expected.len()
                && ours.iter().zip(&expected).all(|(ours, want)| {
                    (ours.1 - want.1).abs() <= MAX_DELTA
                        && (ours.2 - want.2).abs() <= MAX_DELTA
                        && want.0.is_none_or(|glyph| glyph == ours.0)
                });
            if !agrees {
                found.push((case.id.clone(), verdict(&ours, &expected)));
            }
        }
    }
    let expected: Vec<(String, Wrong)> = TRIAGE
        .iter()
        .map(|(id, wrong)| ((*id).to_string(), *wrong))
        .collect();
    let table: Vec<String> = found
        .iter()
        .map(|(id, wrong)| format!("    (\"{id}\", Wrong::{wrong:?}),"))
        .collect();
    let mut tally: BTreeMap<&str, usize> = BTreeMap::new();
    for (_, wrong) in &found {
        *tally.entry(wrong.name()).or_insert(0) += 1;
    }
    assert_eq!(
        found,
        expected,
        "the triage of the cases this crate does not reproduce moved. \
         {} failing, {tally:?}:\n{}",
        found.len(),
        table.join("\n")
    );
    assert_eq!(
        found.len(),
        PASSING.iter().map(|(_, n)| n).sum::<usize>().abs_diff(554),
        "the triage and PASSING disagree about how many cases fail"
    );
}

#[test]
fn the_expected_glyph_names_resolve_except_the_ones_named_here() {
    let mut unresolved: Vec<(String, String)> = Vec::new();
    let mut names = 0usize;
    for (_, cases) in runnable() {
        for case in &cases {
            if case.no_crash {
                continue;
            }
            let bytes = font_bytes(&case.font);
            let face = Sfnt::parse(&bytes).expect("a fixture font is a valid sfnt");
            let cff = face
                .table(u32::from_be_bytes(*b"CFF "))
                .and_then(Cff::parse);
            for (name, _, _) in &case.expected {
                names += 1;
                if glyph_named(&face, cff.as_ref(), name).is_none() {
                    unresolved.push((case.id.clone(), name.clone()));
                }
            }
        }
    }
    let expected: Vec<(String, String)> = UNRESOLVABLE
        .iter()
        .map(|(id, name)| ((*id).to_string(), (*name).to_string()))
        .collect();
    assert_eq!(
        unresolved, expected,
        "the set of expected glyph names this repository cannot resolve moved; \
         every one of them is a case comparing positions and not identity"
    );
    assert_eq!(names, 2593, "the number of expected glyphs moved");
}

#[test]
fn every_runnable_case_produces_what_the_fixture_says() {
    let mut failures: Vec<String> = Vec::new();
    let mut drifted: Vec<(String, usize, char, i32)> = Vec::new();
    let mut passed: BTreeMap<&str, usize> = BTreeMap::new();
    let mut ran = 0usize;
    for (section, cases) in runnable() {
        for case in &cases {
            if case.no_crash {
                continue;
            }
            assert!(
                case.variation.is_none(),
                "{}: a runnable case names a variation",
                case.id
            );
            ran += 1;
            let bytes = font_bytes(&case.font);
            let face = Sfnt::parse(&bytes).expect("a fixture font is a valid sfnt");
            let cff = face
                .table(u32::from_be_bytes(*b"CFF "))
                .and_then(Cff::parse);
            let expected: Vec<(Option<u16>, i32, i32)> = case
                .expected
                .iter()
                .map(|(name, x, y)| (glyph_named(&face, cff.as_ref(), name), *x, *y))
                .collect();
            let ours = shaped(&face, cff.as_ref(), &case.render);
            // A name [`UNRESOLVABLE`] lists compares its position and not its
            // identity; every other one compares both. A position is compared
            // within upstream's own tolerance, and every unit of that
            // tolerance actually spent is collected and asserted below.
            let mut spent: Vec<(String, usize, char, i32)> = Vec::new();
            let agrees = ours.len() == expected.len()
                && ours
                    .iter()
                    .zip(&expected)
                    .enumerate()
                    .all(|(n, (ours, want))| {
                        let (dx, dy) = (ours.1 - want.1, ours.2 - want.2);
                        if dx != 0 {
                            spent.push((case.id.clone(), n, 'x', dx));
                        }
                        if dy != 0 {
                            spent.push((case.id.clone(), n, 'y', dy));
                        }
                        dx.abs() <= MAX_DELTA
                            && dy.abs() <= MAX_DELTA
                            && want.0.is_none_or(|g| g == ours.0)
                    });
            if agrees {
                // Only a case that agrees can spend the tolerance. A case that
                // does not is off by whatever it is off by, and counting that
                // would turn `WITHIN_TOLERANCE` into a list of failures.
                drifted.extend(spent);
                *passed.entry(section).or_insert(0) += 1;
            } else {
                let names: Vec<&str> = case.expected.iter().map(|(n, _, _)| n.as_str()).collect();
                failures.push(format!(
                    "{section} {}: {:?}\n  expected {expected:?} ({names:?})\n  ours     {ours:?}",
                    case.id, case.render
                ));
            }
        }
    }
    // The number of cases each section reproduces, asserted exactly. See
    // [`PASSING`]: for every section but the sixteen Brahmic ones this is the
    // section's whole case count, and for those sixteen it is a ratchet that
    // may rise and may not fall.
    let found: Vec<(&str, usize)> = PASSING
        .iter()
        .map(|(section, _)| (*section, passed.get(section).copied().unwrap_or(0)))
        .collect();
    assert_eq!(
        found,
        PASSING.to_vec(),
        "the number of cases this crate reproduces moved. Up is progress and \
         the table moves with it; down is a regression and the table is not \
         the thing to change.\n{} of {ran} cases did not agree:\n{}",
        failures.len(),
        failures.join("\n")
    );
    assert_eq!(ran, 558, "the number of cases that ran moved");
    let expected: Vec<(String, usize, char, i32)> = WITHIN_TOLERANCE
        .iter()
        .map(|(id, glyph, axis, by)| ((*id).to_string(), *glyph, *axis, *by))
        .collect();
    assert_eq!(
        drifted, expected,
        "the set of coordinates this crate does not reproduce exactly moved; \
         see WITHIN_TOLERANCE for why there are any at all"
    );
}

/// The sections that pass outright, and the ones that do not, kept apart,
/// counted from the cases as this crate shapes them.
///
/// Every section [`WHOLE`] names reproduces every case, and every section
/// [`PASSING`] lists that does is in [`WHOLE`]: milestones 1 to 4's nine,
/// every `MORX` section holding a glyph case, and eleven of milestone 5's
/// sixteen Brahmic sections. Each of the other five is short by exactly its
/// [`TRIAGE`] rows, the cases the vendored face cannot produce that the
/// owner's ruling keeps counted (H-146), and by nothing else. So a section in
/// [`WHOLE`] that loses a case fails here whatever its row in `PASSING`
/// says, and so does a Brahmic section short by anything its triage does not
/// hold. Switching the OpenType Indic model off fails it: `SHKNDA-2` stops
/// being whole.
#[test]
fn every_section_this_crate_claims_is_whole() {
    fn count(of: &BTreeMap<&str, usize>, section: &str) -> usize {
        of.get(section).copied().unwrap_or(0)
    }
    let mut cases: BTreeMap<&str, usize> = BTreeMap::new();
    let mut reproduced: BTreeMap<&str, usize> = BTreeMap::new();
    for (section, runnable) in runnable() {
        for case in runnable.iter().filter(|case| !case.no_crash) {
            *cases.entry(section).or_insert(0) += 1;
            let bytes = font_bytes(&case.font);
            let face = Sfnt::parse(&bytes).expect("a fixture font is a valid sfnt");
            let cff = face
                .table(u32::from_be_bytes(*b"CFF "))
                .and_then(Cff::parse);
            let expected: Vec<(Option<u16>, i32, i32)> = case
                .expected
                .iter()
                .map(|(name, x, y)| (glyph_named(&face, cff.as_ref(), name), *x, *y))
                .collect();
            if reproduces(&shaped(&face, cff.as_ref(), &case.render), &expected) {
                *reproduced.entry(section).or_insert(0) += 1;
            }
        }
    }
    for section in WHOLE {
        assert!(
            PASSING.iter().any(|(name, _)| name == section),
            "{section} is claimed whole and is not in PASSING"
        );
        assert_eq!(
            count(&reproduced, section),
            count(&cases, section),
            "{section} is claimed whole and does not reproduce every case"
        );
    }
    for (section, _) in PASSING {
        if count(&reproduced, section) == count(&cases, section) {
            assert!(
                WHOLE.contains(section),
                "{section} reproduces every case and WHOLE does not claim it"
            );
        }
    }
    // Milestone 5's sections: every one counted, whole or short by its triage.
    let brahmic: Vec<&str> = PASSING
        .iter()
        .map(|(section, _)| *section)
        .filter(|section| {
            ["SHBALI-", "SHKNDA-", "SHLANA-"]
                .iter()
                .any(|script| section.starts_with(script))
        })
        .collect();
    assert_eq!(
        brahmic.len(),
        16,
        "the set of sections milestone 5 is graded on changed: {brahmic:?}"
    );
    let mut short: Vec<&str> = Vec::new();
    for section in &brahmic {
        let triaged = TRIAGE
            .iter()
            .filter(|(id, _)| id.split('/').next() == Some(*section))
            .count();
        let shortfall = count(&cases, section) - count(&reproduced, section);
        assert_eq!(
            shortfall, triaged,
            "{section} is short by {shortfall} cases and TRIAGE holds {triaged} of it"
        );
        if triaged > 0 {
            short.push(*section);
        }
    }
    assert_eq!(
        short,
        ["SHLANA-1", "SHLANA-2", "SHLANA-7", "SHLANA-8", "SHLANA-10"],
        "the Brahmic sections short by what the vendored face cannot produce moved"
    );
    assert_eq!(
        brahmic.len() - short.len(),
        11,
        "the number of Brahmic sections that pass outright moved"
    );
}

#[test]
fn the_sections_this_milestone_declines() {
    let declined: Vec<&str> = DECLINED.iter().map(|(section, _)| *section).collect();
    assert_eq!(
        declined,
        vec!["CMAP-3", "GPOS-5", "MORT-1"],
        "the set of sections this milestone declines changed"
    );
    let mut skipped = 0usize;
    for (section, reason) in DECLINED {
        assert!(reason.len() > 80, "{section} is declined without a reason");
        assert!(
            SECTIONS.iter().any(|(listed, _)| listed == section),
            "{section} is declined and not vendored"
        );
        skipped += parse(section).len();
    }
    // `MORT-1` is declined for good, its table a stated non-goal; every
    // `MORX` section runs.
    let mort = DECLINED
        .iter()
        .find(|(section, _)| *section == "MORT-1")
        .map(|(_, reason)| *reason)
        .expect("MORT-1 is declined");
    assert!(mort.contains("non-goal") && mort.contains("for good"));
    assert!(
        !DECLINED
            .iter()
            .any(|(section, _)| section.starts_with("MORX-")),
        "a MORX section is declined"
    );
    // The declined cases section by section: the two the shapers do not
    // reach, then `MORT-1`.
    let per_section: Vec<(&str, usize)> = DECLINED
        .iter()
        .map(|(section, _)| (*section, parse(section).len()))
        .collect();
    assert_eq!(
        per_section,
        vec![("CMAP-3", 20), ("GPOS-5", 5), ("MORT-1", 1)],
        "the declined sections' cases moved"
    );
    assert_eq!(skipped, 26, "the number of declined cases moved");
    // And the ones that do run, plus the crash tests, plus the declined
    // ones, are the whole corpus.
    let ran: usize = runnable()
        .iter()
        .map(|(_, cases)| cases.iter().filter(|c| !c.no_crash).count())
        .sum();
    let crash: usize = runnable()
        .iter()
        .map(|(_, cases)| cases.iter().filter(|c| c.no_crash).count())
        .sum();
    assert_eq!(ran + crash + skipped, 591, "the corpus changed size");
    // Seven crash tests run: `GSUB-3`'s, and `MORX-14/2`, `MORX-24`,
    // `MORX-34`, `MORX-36` and two of `MORX-41`'s.
    assert_eq!(crash, 7);
    let declined_crash: usize = DECLINED
        .iter()
        .map(|(section, _)| parse(section).iter().filter(|c| c.no_crash).count())
        .sum();
    assert_eq!(declined_crash, 0, "a declined section holds a crash test");
}

/// `SHLANA-10/28` is `SHLANA-10/29`'s text with a `COMBINING GRAPHEME JOINER`
/// typed inside its syllable, and the two fixtures draw the same glyphs at the
/// same places. The joiner is `Default_Ignorable_Code_Point`: it stays inside
/// its cluster (FT-08.5), every lookup sees it, and it leaves the run after
/// `GSUB` (FT-08.8), so the two texts shape alike, glyph for glyph and
/// position for position. Neither reproduces its fixture: both are
/// [`TRIAGE`]'s `Advance` rows, a mark the face's `GPOS` attaches where the
/// fixtures draw it unattached, which is no joiner's doing. `SHLANA-10/41`
/// types the joiner too, and reproduces its fixture ([`PASSING`]).
#[test]
fn a_grapheme_joiner_changes_nothing_but_itself() {
    let cases = parse("SHLANA-10");
    let case = |id: &str| {
        cases
            .iter()
            .find(|case| case.id == id)
            .unwrap_or_else(|| panic!("{id} is vendored"))
    };
    let (with, without) = (case("SHLANA-10/28"), case("SHLANA-10/29"));
    assert!(with.render.contains('\u{34F}'), "/28 types the joiner");
    assert_eq!(
        with.render
            .chars()
            .filter(|c| *c != '\u{34F}')
            .collect::<String>(),
        without.render,
        "/28 is /29's text and the joiner"
    );
    assert_eq!(with.font, without.font);
    assert_eq!(
        with.expected, without.expected,
        "both fixtures draw the same"
    );
    let bytes = font_bytes(&with.font);
    let face = Sfnt::parse(&bytes).expect("a fixture font is a valid sfnt");
    let cff = face
        .table(u32::from_be_bytes(*b"CFF "))
        .and_then(Cff::parse);
    let (ours_with, ours_without) = (
        shaped(&face, cff.as_ref(), &with.render),
        shaped(&face, cff.as_ref(), &without.render),
    );
    assert_eq!(
        ours_with.len(),
        with.expected.len(),
        "the joiner draws nothing"
    );
    assert_eq!(ours_with, ours_without);
    for id in ["SHLANA-10/28", "SHLANA-10/29"] {
        assert!(
            TRIAGE
                .iter()
                .any(|(triaged, wrong)| *triaged == id && *wrong == Wrong::Advance),
            "{id} is triaged for its advance alone"
        );
    }
    assert!(case("SHLANA-10/41").render.contains('\u{34F}'));
    assert!(!TRIAGE.iter().any(|(triaged, _)| *triaged == "SHLANA-10/41"));
}

/// GSUB-3: nine chained lookups, each turning `lol` into ten of itself.
///
/// Upstream's own description states the bar: *"your implementation should
/// stop executing once its internal buffer has reached a size limit"*, and
/// this crate's is [`tinker_pdf_shape::Limits::max_glyphs`]. What is asserted
/// is not only that it returns — a test that hung would time out rather than
/// fail — but that it **says so**, because ruling 10 makes "it shaped" and "it
/// shaped cleanly" different sentences.
#[test]
fn the_billion_laughs_face_stops_rather_than_growing() {
    let cases = parse("GSUB-3");
    assert_eq!(cases.len(), 1);
    let case = &cases[0];
    assert!(case.no_crash);
    let bytes = font_bytes(&case.font);
    let face = Sfnt::parse(&bytes).expect("a fixture font is a valid sfnt");
    let shaper = Shaper::new(&face);
    let (_, runs) = shaper.shape_text(&case.render, BaseDirection::LeftToRight);
    let glyphs: usize = runs.iter().map(|run| run.glyphs().len()).sum();
    assert!(
        glyphs <= 65_536,
        "the buffer grew to {glyphs}, past Limits::max_glyphs"
    );
    let warnings: Vec<_> = runs.iter().flat_map(|run| run.warnings()).collect();
    assert!(
        warnings.contains(&&tinker_pdf_shape::Warning::GlyphBudgetExceeded {
            table: tinker_pdf_shape::Table::Gsub
        }) || warnings.contains(&&tinker_pdf_shape::Warning::OperationBudgetExceeded {
            table: tinker_pdf_shape::Table::Gsub
        }),
        "the run stopped growing and said nothing about it: {warnings:?}"
    );
}

/// The `MORX` crash tests: a rearrangement that rotates its span until the
/// glyph it holds lets go (`MORX-14/2`), a contextual substitution that never
/// advances (`MORX-24`), a chain of insertion subtables each multiplying a
/// laugh by ten (`MORX-34`), an insertion that never advances (`MORX-36`), and
/// a ligature's action list finding its stack shorter than it pops, or a
/// ligature past its list (`MORX-41/3` and `/4`).
///
/// Upstream asks only that they neither crash nor hang. What is asserted
/// beside that is ruling 10's: each run stays within
/// [`tinker_pdf_shape::Limits::max_glyphs`] and **says** what stopped it — the
/// transition ceiling, the glyph ceiling, the empty stack or the table it
/// could not read — and the rotation that ends of its own accord says
/// nothing.
#[test]
fn the_aat_attacks_stop_rather_than_growing_or_looping() {
    use tinker_pdf_shape::Warning;
    let mut seen: Vec<String> = Vec::new();
    for section in ["MORX-14", "MORX-24", "MORX-34", "MORX-36", "MORX-41"] {
        for case in parse(section).iter().filter(|case| case.no_crash) {
            seen.push(case.id.clone());
            let bytes = font_bytes(&case.font);
            let face = Sfnt::parse(&bytes).expect("a fixture font is a valid sfnt");
            let (_, runs) = Shaper::new(&face).shape_text(&case.render, BaseDirection::LeftToRight);
            let glyphs: usize = runs.iter().map(|run| run.glyphs().len()).sum();
            assert!(glyphs <= 65_536, "{}: the run grew to {glyphs}", case.id);
            let warnings: Vec<Warning> = runs
                .iter()
                .flat_map(|run| run.warnings().iter().copied())
                .collect();
            let transitions = warnings
                .iter()
                .any(|w| matches!(w, Warning::TransitionBudgetExceeded { .. }));
            let stopped = match case.id.as_str() {
                "MORX-14/2" => warnings.is_empty(),
                "MORX-24/1" | "MORX-36/1" => transitions,
                "MORX-34/1" => {
                    transitions
                        && warnings
                            .iter()
                            .any(|w| matches!(w, Warning::InsertionBudgetExceeded { .. }))
                }
                "MORX-41/3" => warnings
                    .iter()
                    .any(|w| matches!(w, Warning::ComponentStackEmpty { .. })),
                "MORX-41/4" => warnings
                    .iter()
                    .any(|w| matches!(w, Warning::MalformedAatSubtable { .. })),
                other => panic!("{other} is a crash test this test does not know"),
            };
            assert!(stopped, "{}: {warnings:?}", case.id);
        }
    }
    assert_eq!(
        seen,
        vec![
            "MORX-14/2",
            "MORX-24/1",
            "MORX-34/1",
            "MORX-36/1",
            "MORX-41/3",
            "MORX-41/4"
        ],
        "the AAT crash tests moved"
    );
}

/// A ligature carries **its own** advance, not the one its first component had.
///
/// This is the regression test for the ordering defect this milestone found in
/// itself, reduced to the cheapest shape that shows it. `GSUB` type 4 replaces
/// `f` and `l` with a single `fl`, and it does so by rewriting the first
/// glyph's index and removing the second — deliberately leaving the position
/// alone, because `GPOS` may already have moved it. So a shaper that filled in
/// `hmtx` advances *before* substitution leaves the ligature carrying `f`'s
/// 362 units instead of `fl`'s 605, and every glyph after it on the line sits
/// 243 units too far left.
///
/// text-rendering-tests GSUB-2 is what actually caught it, at 164 units on an
/// Ethiopic medial numeral. This says the same thing in three assertions
/// against a face the corpus already ships, so the next person to reorder
/// `Shaper::shape` finds out here rather than in a section count.
///
/// The cluster is asserted beside the advance because the two are the same
/// promise: a ligature stands for the text of everything it replaced, and it
/// keeps the *smallest* of their clusters so that milestone 7 can rebuild
/// `/ToUnicode` from it.
#[test]
fn a_ligature_carries_its_own_advance_and_the_first_components_cluster() {
    let bytes = font_bytes("TestGPOSOne.ttf");
    let face = Sfnt::parse(&bytes).expect("a fixture font is a valid sfnt");

    let f = face.glyph_for_char('f').expect("the face has an f");
    let ligature = face.glyph_for_char('\u{FB02}').expect("the face has an fl");
    let (narrow, wide) = (
        face.advance(f).expect("f has an advance"),
        face.advance(ligature).expect("fl has an advance"),
    );
    assert_ne!(
        narrow, wide,
        "this face no longer distinguishes the two advances, so the test \
         cannot tell the two orderings apart any more"
    );

    let shaper = Shaper::new(&face);
    let (_, runs) = shaper.shape_text("fl", BaseDirection::LeftToRight);
    let glyphs: Vec<_> = runs.iter().flat_map(|run| run.glyphs()).copied().collect();
    assert_eq!(glyphs.len(), 1, "f and l did not ligate: {glyphs:?}");
    assert_eq!(glyphs[0].glyph, ligature);
    assert_eq!(
        glyphs[0].x_advance,
        i32::from(wide),
        "the ligature kept the advance of the glyph it was substituted from"
    );
    assert_eq!(
        glyphs[0].cluster, 0,
        "the ligature does not point at the first byte it stands for"
    );
}

#[test]
fn the_suite_covers_the_sections_it_claims_to() {
    let mut totals: BTreeMap<&str, (usize, usize)> = BTreeMap::new();
    for (section, cases) in runnable() {
        for case in &cases {
            if case.no_crash {
                continue;
            }
            let bytes = font_bytes(&case.font);
            let face = Sfnt::parse(&bytes).expect("a fixture font is a valid sfnt");
            let cff = face
                .table(u32::from_be_bytes(*b"CFF "))
                .and_then(Cff::parse);
            let expected: Vec<(Option<u16>, i32, i32)> = case
                .expected
                .iter()
                .map(|(name, x, y)| (glyph_named(&face, cff.as_ref(), name), *x, *y))
                .collect();
            let bare = naive(&face, &case.render);
            let entry = totals.entry(section).or_insert((0, 0));
            entry.0 += 1;
            let same = bare.len() == expected.len()
                && bare.iter().zip(&expected).all(|(bare, want)| {
                    bare.1 == want.1 && bare.2 == want.2 && want.0.is_none_or(|g| g == bare.0)
                });
            if !same {
                entry.1 += 1;
            }
        }
    }
    let found: Vec<(&str, usize, usize)> = totals
        .iter()
        .map(|(section, (all, discriminating))| (*section, *all, *discriminating))
        .collect();
    assert_eq!(
        found,
        EXPECTED.to_vec(),
        "the per-section fixture counts moved"
    );
    for (section, all, discriminating) in EXPECTED {
        if NOT_ABOUT_LOOKUPS.contains(section) {
            assert_eq!(
                *discriminating, 0,
                "{section} is listed as testing the `cmap` rather than the \
                 lookups, so it cannot have a discriminating case; if it has \
                 one, it belongs under the rule below instead"
            );
            continue;
        }
        if ABOUT_LEAVING_THE_RUN.contains(section) {
            assert_eq!(
                *discriminating, 0,
                "{section} is listed as holding a machine to leaving its run as \
                 typed, so it cannot have a discriminating case; if it has one, \
                 it belongs under the rule below instead"
            );
            continue;
        }
        assert!(
            *discriminating > 0,
            "{section} has {all} cases and not one of them would fail if the \
             shaper were deleted"
        );
    }
    // Every section vendored is counted above, or declined, or a section of
    // crash tests alone, run by a test of its own, and each is exactly one of
    // the three: a section added to `SECTIONS` and neither counted nor
    // declined would be a section that quietly ran nothing.
    for (section, _) in SECTIONS {
        let counted = EXPECTED.iter().any(|(name, _, _)| name == section);
        let declined = DECLINED.iter().any(|(name, _)| name == section);
        let crash_only = CRASH_ONLY.contains(section);
        assert_eq!(
            usize::from(counted) + usize::from(declined) + usize::from(crash_only),
            1,
            "{section} is counted, declined or a section of crash tests, exactly once"
        );
    }
    for section in CRASH_ONLY {
        let cases = parse(section);
        assert!(
            !cases.is_empty() && cases.iter().all(|case| case.no_crash),
            "{section} is listed as holding crash tests alone"
        );
    }
}

/// The sections whose every case is a crash test, each run by a test of its
/// own: [`the_billion_laughs_face_stops_rather_than_growing`] and
/// [`the_aat_attacks_stop_rather_than_growing_or_looping`].
const CRASH_ONLY: [&str; 4] = ["GSUB-3", "MORX-24", "MORX-34", "MORX-36"];

/// Sections whose every case holds a state machine to leaving the run as it
/// was typed.
///
/// The discriminating count above is measured against the same text with no
/// shaping at all, so a section whose expected output *is* the typed text
/// agrees with that baseline by construction, however right or wrong the
/// machine is. `MORX-3`, "Rearrangement without Marking", asks verbs to move
/// nothing where no glyph was marked last, and `MORX-5`, "Rearrangement
/// underflow", asks verbs to leave a span shorter than they name: what
/// discriminates them is that the face's chain runs at all — every other
/// `MORX` section shows it does, through the same rearrangement subtable —
/// and `tests/aat.rs` holds both readings to machines of its own
/// (`a_span_needs_a_last_glyph_and_starts_where_the_machine_did`,
/// `a_span_shorter_than_its_verb_is_left_as_it_is`). The exemption is
/// narrow on purpose: every other section stays under the ordinary rule.
const ABOUT_LEAVING_THE_RUN: [&str; 2] = ["MORX-3", "MORX-5"];

/// Sections whose subject is the `cmap` and not the lookup tables.
///
/// The discriminating count above is measured against the same text through the
/// same `cmap` with **no lookups at all**, which is the right baseline for a
/// GSUB or GPOS section and is no baseline whatever for a `cmap` one: both runs
/// go through the character-to-glyph mapping, so they agree by construction
/// however wrong that mapping is.
///
/// So CMAP-4 is exempted rather than left to read as covered. What discriminates
/// *it* is that `tinker_pdf_font` reads a format 13 subtable at all — before it
/// did, `lookup_cmap` returned `None` for every character in the face and the
/// section was declined by name. The exemption is narrow on purpose: CMAP-1 and
/// CMAP-2 are variation-selector sections and do reach the lookups, so they
/// stay under the ordinary rule.
const NOT_ABOUT_LOOKUPS: [&str; 1] = ["CMAP-4"];

/// Each code point's `Canonical_Combining_Class` where it is not 0: field 3
/// of the vendored `UnicodeData.txt`. A range's first and last lines carry
/// class 0, so no range is expanded.
fn combining_classes() -> BTreeMap<u32, u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data/ucd/UnicodeData.txt");
    let data = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{} could not be read: {error}", path.display()));
    let mut out = BTreeMap::new();
    for line in data.lines() {
        let fields: Vec<&str> = line.split(';').collect();
        let (Some(code), Some(class)) = (fields.first(), fields.get(3)) else {
            continue;
        };
        let (Ok(code), Ok(class)) = (u32::from_str_radix(code, 16), class.parse::<u8>()) else {
            continue;
        };
        if class != 0 {
            out.insert(code, class);
        }
    }
    out
}

/// `text` in canonical order: every adjacent pair whose first class is
/// greater than the second, and the second not 0, exchanged until no such
/// pair is left — the Unicode Standard's canonical ordering, over the text
/// as typed, pair by pair as the standard states it rather than as the
/// crate sorts. The cluster model decomposes a Brahmic run before it orders
/// it, and every character of the corpus's Brahmic sections that decomposes
/// — Balinese and Kannada vowels — decomposes into characters of class 0,
/// which the ordering never moves, so the text as typed orders as the text
/// decomposed does.
fn canonical_order(text: &str, classes: &BTreeMap<u32, u8>) -> String {
    let class = |c: char| classes.get(&u32::from(c)).copied().unwrap_or(0);
    let mut chars: Vec<char> = text.chars().collect();
    let mut exchanged = true;
    while exchanged {
        exchanged = false;
        for at in 1..chars.len() {
            let (first, second) = (class(chars[at - 1]), class(chars[at]));
            if first > second && second != 0 {
                chars.swap(at - 1, at);
                exchanged = true;
            }
        }
    }
    chars.into_iter().collect()
}

/// Whether `ours` is what `expected` says, as
/// `every_runnable_case_produces_what_the_fixture_says` judges it: as many
/// glyphs, each within `MAX_DELTA` and the same glyph where its name
/// resolves.
fn reproduces(ours: &[(u16, i32, i32)], expected: &[(Option<u16>, i32, i32)]) -> bool {
    ours.len() == expected.len()
        && ours.iter().zip(expected).all(|(ours, want)| {
            (ours.1 - want.1).abs() <= MAX_DELTA
                && (ours.2 - want.2).abs() <= MAX_DELTA
                && want.0.is_none_or(|glyph| glyph == ours.0)
        })
}

/// The cases of the corpus typed out of canonical order: each a Tai Tham
/// class-230 mark typed before `SAKOT` (U+1A60, class 9).
const OUT_OF_CANONICAL_ORDER: [&str; 8] = [
    "SHLANA-2/14",
    "SHLANA-3/2",
    "SHLANA-6/3",
    "SHLANA-6/7",
    "SHLANA-7/3",
    "SHLANA-7/4",
    "SHLANA-7/6",
    "SHLANA-10/21",
];

/// Canonical ordering loses no case (FT-08.16, H-145): the shaper puts a
/// Brahmic run's marks in canonical order, which the owner's ruling lets it
/// do only where that loses no case [`PASSING`] counts. The runnable cases
/// whose text the standard's ordering moves are exactly
/// [`OUT_OF_CANONICAL_ORDER`]'s eight, each reproduces its fixture, and each
/// shapes, glyph for glyph and position for position, as its text typed in
/// canonical order does. A case typed out of order that no longer reproduces
/// its fixture, or a new one, fails here by name.
#[test]
fn the_cases_typed_out_of_canonical_order_keep_their_rows() {
    let classes = combining_classes();
    let mut moved: Vec<String> = Vec::new();
    for (_, cases) in runnable() {
        for case in &cases {
            if case.no_crash {
                continue;
            }
            let ordered = canonical_order(&case.render, &classes);
            if ordered == case.render {
                continue;
            }
            moved.push(case.id.clone());
            let bytes = font_bytes(&case.font);
            let face = Sfnt::parse(&bytes).expect("a fixture font is a valid sfnt");
            let cff = face
                .table(u32::from_be_bytes(*b"CFF "))
                .and_then(Cff::parse);
            let expected: Vec<(Option<u16>, i32, i32)> = case
                .expected
                .iter()
                .map(|(name, x, y)| (glyph_named(&face, cff.as_ref(), name), *x, *y))
                .collect();
            let typed = shaped(&face, cff.as_ref(), &case.render);
            assert!(
                reproduces(&typed, &expected),
                "{}, typed out of canonical order, no longer reproduces its fixture",
                case.id
            );
            assert_eq!(
                typed,
                shaped(&face, cff.as_ref(), &ordered),
                "{} shapes otherwise than its text in canonical order",
                case.id
            );
        }
    }
    assert_eq!(
        moved, OUT_OF_CANONICAL_ORDER,
        "the cases typed out of canonical order moved"
    );
}

/// The suite's own ordering, which [`the_cases_typed_out_of_canonical_order_keep_their_rows`]
/// reads the corpus with, is the canonical one: a pair out of class order is
/// exchanged, a starter (class 0) is never crossed, and text already in
/// order is left alone. A class-230 mark before `SAKOT` (U+1A60, class 9) is
/// the pair every case typed out of order holds.
#[test]
fn the_suites_own_ordering_is_canonical() {
    let classes = combining_classes();
    assert_eq!(classes.get(&0x0301), Some(&230));
    assert_eq!(classes.get(&0x1A60), Some(&9));
    assert_eq!(classes.get(&0x0041), None);
    // U+0301 (230) before U+0323 (220): exchanged.
    assert_eq!(
        canonical_order("a\u{301}\u{323}", &classes),
        "a\u{323}\u{301}"
    );
    // A class-230 mark before SAKOT: exchanged.
    assert_eq!(
        canonical_order("\u{1A75}\u{1A60}", &classes),
        "\u{1A60}\u{1A75}"
    );
    // A starter between them is never crossed.
    assert_eq!(
        canonical_order("\u{301}a\u{323}", &classes),
        "\u{301}a\u{323}"
    );
    // Already in order, and equal classes, are left alone.
    assert_eq!(
        canonical_order("a\u{323}\u{301}", &classes),
        "a\u{323}\u{301}"
    );
    assert_eq!(
        canonical_order("a\u{301}\u{300}", &classes),
        "a\u{301}\u{300}"
    );
    // Three out of order sort fully.
    assert_eq!(
        canonical_order("a\u{301}\u{328}\u{323}", &classes),
        "a\u{328}\u{323}\u{301}"
    );
}
