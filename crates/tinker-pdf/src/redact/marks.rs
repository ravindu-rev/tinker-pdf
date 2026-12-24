//! The marks of a redaction that is still to be applied (12.5.6.23): annotations that say
//! what is to go of a page and what is to stand there then, for someone to look over first.
//!
//! A mark is an [`Annotation`] as any other is. [`Annotation::redact`] makes one over text
//! and [`Annotation::redact_rect`] one over a rectangle, [`crate::annotate`] puts it on a
//! page, changes it and takes it off again, and it draws each region outlined and crossed,
//! with all that is under it there to be read. Nothing is gone before a mark is applied.

use tinker_pdf_cos::DocumentEditor;

use crate::annotate::on_page_from;
use crate::annotations::{Annotation, AnnotationKind, AnnotationPayload};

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
