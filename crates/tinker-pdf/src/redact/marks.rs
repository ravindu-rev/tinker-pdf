//! The marks of a redaction that is still to be applied (12.5.6.23): annotations that say
//! what is to go of a page and what is to stand there then, for someone to look over first.
//!
//! A mark is an [`Annotation`] as any other is. [`Annotation::redact`] makes one over text
//! and [`Annotation::redact_rect`] one over a rectangle, [`crate::annotate`] puts it on a
//! page, changes it and takes it off again, and it draws each region outlined and crossed,
//! with all that is under it there to be read. Nothing is gone before a mark is applied.

use std::collections::HashSet;

use tinker_pdf_cos::appearance::{redaction_overlay, Drawn};
use tinker_pdf_cos::{
    decode_text_string, Dict, DocumentEditor, Name, ObjRef, Object, Rect, Resolve,
};

use super::annotated::listed;
use super::regions::{in_steps, joined, most_steps, over, quads_of, MOST};
use super::shares::Shares;
use super::{apply_reading, note, AnnotationAt, Asked, Redaction, RedactionOptions};
use super::{RedactionReport, RedactionWarning};
use crate::annotate::on_page_from;
use crate::annotations::{Annotation, AnnotationKind, AnnotationPayload};
use crate::content_filter::{bounds_of, corners, union, Bounds};
use crate::drawers::Drawers;

/// The exemptions of the Freedom of Information Act of the United States (5 U.S.C. 552(b)),
/// each as the code that a redaction made under it is told by
/// ([`Annotation::set_redaction_codes`]).
pub const FOIA_CODES: [&str; 16] = [
    "(b)(1)(A)",
    "(b)(1)(B)",
    "(b)(2)",
    "(b)(3)(A)",
    "(b)(3)(B)",
    "(b)(4)",
    "(b)(5)",
    "(b)(6)",
    "(b)(7)(A)",
    "(b)(7)(B)",
    "(b)(7)(C)",
    "(b)(7)(D)",
    "(b)(7)(E)",
    "(b)(7)(F)",
    "(b)(8)",
    "(b)(9)",
];

/// The exemptions of its Privacy Act (5 U.S.C. 552a), as [`FOIA_CODES`] has those of that.
pub const PRIVACY_ACT_CODES: [&str; 10] = [
    "(d)(5)", "(j)(1)", "(j)(2)", "(k)(1)", "(k)(2)", "(k)(3)", "(k)(4)", "(k)(5)", "(k)(6)",
    "(k)(7)",
];

/// What the words over a region are set in where a mark that is given codes has nothing for
/// that: as large as the region has room for, in black or in white, whichever its fill lets
/// be read.
const LETTERING: &str = "/Helv 0 Tf";

/// The marks on page `page`, as `editor` has them, in the order they are painted. `None`
/// where there is no such page.
///
/// Each is what [`crate::annotate::on_page`] has for it, [`Annotation::reference`] among that
/// to change it by or to take it off with.
#[must_use]
pub fn marks(editor: &DocumentEditor, page: u32) -> Option<Vec<Annotation>> {
    let mut marks = Vec::new();
    let mut first = 0;
    loop {
        let list = on_page_from(editor, page, first)?;
        first += list.annotations.len();
        let is_all = list.dropped == 0 || list.annotations.is_empty();
        let found = list.annotations.into_iter();
        marks.extend(found.filter(|one| one.kind == AnnotationKind::Redact));
        if is_all {
            return Some(marks);
        }
    }
}

impl Annotation {
    /// Has a mark say why what is under it goes, by the codes of the reasons: the numbers of
    /// a law's exemptions, as [`FOIA_CODES`] are, or an office's own. Once it is applied they
    /// stand over each of its regions, one after another with a comma between.
    ///
    /// A document has no other entry for them than the words of the mark (`/OverlayText`;
    /// 12.5.6.23), so they take the place of any that it had, and none at all has it say
    /// nothing. An annotation of another kind stays what it is.
    ///
    /// ```
    /// use tinker_pdf::Annotation;
    ///
    /// let mut mark =
    ///     Annotation::redact(&[[68.0, 182.0, 126.0, 182.0, 68.0, 166.0, 126.0, 166.0]]);
    /// mark.set_redaction_codes(&["(b)(6)", "(b)(7)(C)"]);
    /// assert_eq!(mark.redaction_codes(), ["(b)(6)", "(b)(7)(C)"]);
    /// // The second reason was none.
    /// mark.set_redaction_codes(&["(b)(6)"]);
    /// assert_eq!(mark.redaction_codes(), ["(b)(6)"]);
    /// ```
    pub fn set_redaction_codes(&mut self, codes: &[&str]) {
        let AnnotationPayload::Redact {
            overlay_text,
            default_appearance,
            ..
        } = &mut self.payload
        else {
            return;
        };
        *overlay_text = (!codes.is_empty()).then(|| codes.join(", "));
        if overlay_text.is_some() && default_appearance.is_none() {
            *default_appearance = Some(LETTERING.into());
        }
    }

    /// The codes a mark has ([`Annotation::set_redaction_codes`]): its words between one
    /// comma and the next, whatever program wrote it.
    #[must_use]
    pub fn redaction_codes(&self) -> Vec<&str> {
        let AnnotationPayload::Redact { overlay_text, .. } = &self.payload else {
            return Vec::new();
        };
        let codes = overlay_text.iter().flat_map(|text| text.split(','));
        codes
            .map(str::trim)
            .filter(|code| !code.is_empty())
            .collect()
    }
}

/// Applies the marks on page `page`: what each covers is redacted as [`apply_with`](super::apply_with) does with
/// `options`, what it says is to stand there then is drawn over it (12.5.6.23), and the mark is
/// gone. A page that has none stays as it is. `None` where [`apply`](super::apply) is that.
///
/// A mark covers its quadrilaterals, or all of its rectangle where it has none. Over them
/// stands the form it names (`/RO`), or else what it fills them with and what it says, once or
/// for as long as there is room; and a mark that asks for none of that leaves them bare, as if
/// nothing had ever been there. One that cannot be drawn as it asks is black, and named
/// ([`RedactionWarning::UndrawnOverlay`]); one that is at no place covers nothing that could
/// be told, so it stays and is named too ([`RedactionWarning::UnplacedMark`]).
///
/// What the marks of a page say stands on it from then on, so it is no residue of what went
/// ([`super::Residue`]), here or on any other page.
///
/// ```
/// use tinker_pdf::redact::{self, RedactionOptions};
/// # use tinker_pdf::{annotate, Annotation, DocumentBuilder, Document};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_base_font(b"F1", b"Helvetica");
/// # builder.add_page(200.0, 200.0, |page| page.text(b"F1", 12.0, 20.0, 150.0, "Zoe Quill"));
/// # let document = Document::open(builder.finish()).unwrap();
/// let mut editor = document.editor();
/// # let mark = Annotation::redact_rect((10.0, 140.0, 190.0, 170.0));
/// # annotate::add(&mut editor, 0, &mark).unwrap();
/// for page in 0..editor.page_count() {
///     let done = redact::apply_marks(&mut editor, page, &RedactionOptions::default());
///     let done = done.expect("the page is there");
///     println!("{} marks applied, {} glyphs gone", done.applied, done.glyphs);
///     # assert_eq!((done.applied, done.glyphs), (1, 9));
/// }
/// ```
pub fn apply_marks(
    editor: &mut DocumentEditor,
    page: u32,
    options: &RedactionOptions,
) -> Option<RedactionReport> {
    let _entry = editor.enter("redact::apply_marks");
    let applied = editor.if_arrived(|editor| marks_applied(editor, page, options));
    applied.ok()?
}

/// [`apply_marks`] of what is there of the document.
fn marks_applied(
    editor: &mut DocumentEditor,
    page: u32,
    options: &RedactionOptions,
) -> Option<RedactionReport> {
    let reference = editor.page_ref(page)?;
    let Marks {
        places,
        regions,
        looks,
        warnings,
    } = Marks::read(editor, reference, MOST_DRAWN);
    let mut report = RedactionReport::default();
    if !places.is_empty() {
        // What the pages share is not another for what is put beside them.
        let shares = editor.take_note::<Shares>();
        let overlays = looks.into_iter().map(|look| editor.add_drawn(look));
        let overlays: Vec<ObjRef> = overlays.collect();
        if let Some(shares) = shares {
            editor.leave_note(shares);
        }
        let areas: Vec<Redaction> = regions
            .into_iter()
            .map(|(region, is_black)| over(region, is_black))
            .collect();
        let asked = Asked {
            areas: &areas,
            marks: &places,
            overlays: &overlays,
        };
        report = apply_reading(editor, page, &asked, options, Drawers::read)?;
        report.applied = places.len();
    }
    for warning in warnings {
        note(&mut report.warnings, warning);
    }
    Some(report)
}

/// How many bytes the operators come to that draw what the marks of a page ask for, all of
/// them together: a mark is some dozens of bytes, and one that repeats its words until there
/// is no more room is given tens of thousands for them (ruling 1).
const MOST_DRAWN: usize = 16 << 20;

/// What the marks of a page ask for.
#[derive(Default)]
struct Marks {
    /// Their places among the annotations of the page, but for those that are nowhere.
    places: Vec<usize>,
    /// What they cover, and whether that is to be black.
    regions: Vec<(Bounds, bool)>,
    /// What is drawn over that.
    looks: Vec<Drawn>,
    warnings: Vec<RedactionWarning>,
}

impl Marks {
    /// Reads the marks that `page` lists, and draws for them until that comes to `most` bytes.
    fn read(editor: &DocumentEditor, page: ObjRef, most: usize) -> Marks {
        let mut marks = Marks::default();
        let kind = editor.intern(b"Redact");
        let mut found = Vec::new();
        let mut met: HashSet<AnnotationAt> = HashSet::new();
        for (place, (at, mark)) in listed(editor, page).into_iter().enumerate() {
            if Resolve::resolve_key(editor, &mark, Name::SUBTYPE).as_name() != Some(kind) {
                continue;
            }
            let own = Rect::read(editor, &mark, editor.intern(b"Rect"));
            let own = own.map(|Rect { x0, y0, x1, y1 }| [x0, y0, x1, y1]);
            let (mut quads, is_whole) = quads_of(editor, &mark);
            // What it says of its regions and cannot be read is somewhere in its rectangle.
            if quads.is_empty() || !is_whole {
                quads.extend(own.map(corners));
            }
            if quads.is_empty() {
                note(
                    &mut marks.warnings,
                    RedactionWarning::UnplacedMark { marks: 1 },
                );
                continue;
            }
            marks.places.push(place);
            // One that the page lists twice is one.
            if met.insert(at) {
                found.push((mark, own, quads));
            }
        }
        let steps = most_steps(found.iter().map(|(_, _, quads)| quads.len()).sum());
        let mut left = most;
        for (mark, own, quads) in found {
            let Some(whole) = bounds_of(quads.iter().flatten().copied()) else {
                continue;
            };
            let place = match (own, states(editor, &mark, b"RO")) {
                // Its corner is where that of the form is.
                (Some(own), true) => own,
                (Some(own), false) => union(whole, own),
                (None, _) => whole,
            };
            let [x0, y0, x1, y1] = place;
            let is_drawn = left > 0 && marks.looks.len() < MOST;
            let place = is_drawn.then_some(Rect { x0, y0, x1, y1 });
            let look = place.and_then(|place| redaction_overlay(editor, &mark, place));
            left = left.saturating_sub(look.as_ref().map_or(0, |look| look.form.data.len()));
            // One that covers no more than a line has no room for any.
            let has_room = whole[0] < whole[2] && whole[1] < whole[3];
            let is_black = look.is_none() && has_room && asks_for_a_look(editor, &mark);
            marks.looks.extend(look);
            if is_black {
                note(
                    &mut marks.warnings,
                    RedactionWarning::UndrawnOverlay { marks: 1 },
                );
            }
            let areas = quads.into_iter().flat_map(|quad| in_steps(quad, steps));
            marks.regions.extend(areas.map(|area| (area, is_black)));
        }
        let count = marks.regions.len();
        marks.regions = joined(std::mem::take(&mut marks.regions));
        if marks.regions.len() < count {
            note(
                &mut marks.warnings,
                RedactionWarning::JoinedRegions { regions: count },
            );
        }
        marks
    }
}

/// Whether `mark` has the entry `key`, which is not null.
fn states(editor: &DocumentEditor, mark: &Dict, key: &[u8]) -> bool {
    !Resolve::resolve_key(editor, mark, editor.intern(key)).is_null()
}

/// Whether `mark` says that something is to stand where what it covers was: a form, a colour
/// but for the one of nothing, or words.
fn asks_for_a_look(editor: &DocumentEditor, mark: &Dict) -> bool {
    let entry = |key: &[u8]| Resolve::resolve_key(editor, mark, editor.intern(key));
    let has_words = |words: &Object| match words.as_string() {
        Some(words) => !decode_text_string(&words.bytes).trim().is_empty(),
        None => !words.is_null(),
    };
    let is_filled = |fill: &Object| match fill.as_array() {
        Some(fill) => !fill.is_empty(),
        None => !fill.is_null(),
    };
    states(editor, mark, b"RO") || is_filled(&entry(b"IC")) || has_words(&entry(b"OverlayText"))
}

#[cfg(test)]
mod tests {
    use super::super::tests_support::open;
    use super::*;

    /// However many marks there are and however often each says its words, what is drawn for
    /// a page is bounded, and what the others covered is black.
    #[test]
    fn a_page_is_given_no_more_than_so_much_to_draw() {
        let mark = "<< /Type /Annot /Subtype /Redact /Rect [0 0 100 20] /IC [1 1 1] \
                    /OverlayText (No) /Repeat true /DA (/Helv 9 Tf 0 g) >>\n";
        let file = format!(
            "%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
             2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
             3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Annots [{}] >>\nendobj\n\
             trailer\n<< /Size 4 /Root 1 0 R >>\n%%EOF\n",
            mark.repeat(5)
        );
        let editor = DocumentEditor::new(open(file.into_bytes()));
        let page = editor.page_ref(0).expect("a page");
        let all = Marks::read(&editor, page, MOST_DRAWN);
        assert_eq!((all.places.len(), all.looks.len()), (5, 5));
        assert!(all.warnings.is_empty() && all.regions.iter().all(|(_, black)| !black));
        let each = all.looks[0].form.data.len();
        for (most, drawn) in [(0, 0), (1, 1), (each, 1), (each + 1, 2), (3 * each, 3)] {
            let some = Marks::read(&editor, page, most);
            assert_eq!((some.places.len(), some.looks.len()), (5, drawn), "{most}");
            let black = some
                .regions
                .iter()
                .filter(|(_, is_black)| *is_black)
                .count();
            assert_eq!(black, 5 - drawn, "{most}");
            let undrawn = RedactionWarning::UndrawnOverlay { marks: 5 - drawn };
            assert_eq!(some.warnings, [undrawn], "{most}");
        }
    }
}
