//! A caret (12.5.6.11).

use crate::doc::CosDocument;
use crate::object::Dict;
use crate::pages::Rect;

use super::entries::{drawn_rect, stroke_color_of};
use super::paint::op;

/// A caret (12.5.6.11), the mark where text is to be inserted: filled in
/// `/C` inside `/Rect` less Table 180's `/RD`, "the actual boundaries of the
/// underlying caret".
///
/// 12.5.6.11 names the symbol and not its outline, so this draws the
/// typographic caret: a spike rising from the middle of the bottom edge to
/// the top, its two sides cubics bowed inward from the bottom corners, the
/// bottom edge straight. An absent `/C` fills black, as a line strokes;
/// an empty one is 12.5.2's transparent, and there is nothing to draw.
///
/// `/Sy /P` asks for a paragraph symbol "associated with the caret", and
/// 12.5.6.11 places it nowhere; the caret is drawn and the symbol is not,
/// and the feature doc's refusal table names it.
pub(super) fn caret(
    doc: &CosDocument,
    annotation: &Dict,
    rect: Rect,
    out: &mut Vec<u8>,
) -> Option<()> {
    let color = stroke_color_of(doc, annotation).ok()??;
    let caret = drawn_rect(doc, annotation, rect).ok()?;
    let middle = (caret.x0 + caret.x1) / 2.0;
    let half = (caret.y0 + caret.y1) / 2.0;
    op(out, &color, b"rg");
    op(out, &[caret.x0, caret.y0], b"m");
    op(
        out,
        &[middle, caret.y0, middle, half, middle, caret.y1],
        b"c",
    );
    op(
        out,
        &[middle, half, middle, caret.y0, caret.x1, caret.y0],
        b"c",
    );
    out.extend_from_slice(b"h\nf\n");
    Some(())
}
