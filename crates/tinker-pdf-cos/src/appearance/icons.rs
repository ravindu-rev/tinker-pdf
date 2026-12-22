//! The icons a `/Name` asks for and the standard does not draw, each by the
//! design `docs/design/annotation-looks.md` states.

use crate::doc::CosDocument;
use crate::object::Dict;
use crate::pages::Rect;

use super::entries::color_of;
use super::paint::{inset, op};

/// A text annotation's sticky note (12.5.6.4): a page with two rule lines in
/// `/C`, a yellow without one.
///
/// Drawn at whatever size the rectangle gives, because viewers vary on
/// whether they force the conventional 20x20 and a note that ignores its own
/// rectangle looks like a bug.
pub(super) fn note(
    doc: &CosDocument,
    annotation: &Dict,
    rect: Rect,
    out: &mut Vec<u8>,
) -> Option<()> {
    let color = color_of(doc, annotation, b"C")
        .ok()?
        .unwrap_or([1.0, 0.82, 0.0]);
    let page = inset(rect, 1.0);
    let (w, h) = (page.x1 - page.x0, page.y1 - page.y0);
    if w <= 0.0 || h <= 0.0 {
        return None;
    }

    op(out, &color, b"rg");
    op(out, &[0.0, 0.0, 0.0], b"RG");
    op(out, &[(h * 0.05).clamp(0.4, 1.5)], b"w");
    op(out, &[page.x0, page.y0, w, h], b"re");
    out.extend_from_slice(b"B\n");

    for fraction in [0.35, 0.6] {
        let y = page.y0 + h * fraction;
        op(out, &[page.x0 + w * 0.2, y], b"m");
        op(out, &[page.x1 - w * 0.2, y], b"l");
    }
    out.extend_from_slice(b"S\n");
    Some(())
}
