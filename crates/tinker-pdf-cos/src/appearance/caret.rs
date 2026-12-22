//! A caret (12.5.6.11).

use crate::object::Dict;
use crate::pages::Rect;
use crate::resolve::Resolve;

use super::entries::{drawn_rect, name_of, stroke_color_of};
use super::icons::{pilcrow, PILCROW_WIDTH};
use super::paint::{op, trace};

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
/// `/Sy /P` has a paragraph symbol "associated with the caret": a pilcrow in
/// the upper right quarter of its box, by the design
/// `docs/design/annotation-looks.md` states. A `/Sy` that Table 180 does not
/// name declines the caret.
pub(super) fn caret(
    doc: &dyn Resolve,
    annotation: &Dict,
    rect: Rect,
    out: &mut Vec<u8>,
) -> Option<()> {
    let color = stroke_color_of(doc, annotation).ok()??;
    let caret = drawn_rect(doc, annotation, rect).ok()?;
    let paragraph = match name_of(doc, annotation, b"Sy").ok()?.as_deref() {
        None | Some(b"None") => false,
        Some(b"P") => true,
        Some(_) => return None,
    };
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
    if paragraph {
        let (wide, high) = (caret.x1 - middle, caret.y1 - half);
        let height = 0.9 * high.min(wide / PILCROW_WIDTH);
        let left = middle + (wide - height * PILCROW_WIDTH) / 2.0;
        trace(out, &pilcrow(left, half, height), (0.0, 0.0));
        out.extend_from_slice(b"f\n");
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::super::tests::{content_of, helvetica_form};

    /// The symbol stands in the upper right quarter of the caret's box, by its
    /// height or by its width, over the caret as it is without one; and a name
    /// Table 180 does not list declines both.
    #[test]
    fn a_carets_paragraph_symbol_is_in_its_box() {
        let doc = helvetica_form();
        let caret = |entries: &str| {
            content_of(
                &doc,
                &format!("<< /Subtype /Caret /Rect [0 0 120 90] {entries} >>"),
            )
        };
        // The symbol's two feet, and the upper right corner of its bar.
        let corners = |entries: &str| {
            let bare = caret(&format!("{entries} /Sy /None")).expect("a caret");
            assert_eq!(caret(entries).as_deref(), Some(bare.as_str()));
            let content = caret(&format!("{entries} /Sy /P")).expect("a caret");
            let symbol = content.strip_prefix(bare.as_str()).expect("the caret");
            assert!(symbol.ends_with("h\nf\n"), "{symbol}");
            let points: Vec<&str> = symbol
                .lines()
                .filter_map(|line| line.strip_suffix(" l"))
                .collect();
            [points[0], points[5], points[8]].map(str::to_owned)
        };
        // A quarter of sixty by forty-five: nine tenths of its height is 40.5, and
        // the symbol's width, 24.046875, leaves 17.9765625 at each side.
        assert_eq!(corners(""), ["86.8359 45", "99.4922 45", "102.0234 85.5"]);
        // One of ten by forty-five, by /RD: nine tenths of its width is nine, which
        // leaves a half at each side.
        assert_eq!(
            corners("/RD [50 0 50 0]"),
            ["63.8158 45", "68.5526 45", "69.5 60.1579"]
        );
        for malformed in ["/Sy /Q", "/Sy (P)", "/Sy 1"] {
            assert_eq!(caret(malformed), None, "{malformed}");
        }
    }
}
