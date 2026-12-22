//! A watermark (12.5.6.22), by the design `docs/design/annotation-looks.md`
//! states.

use crate::object::Dict;
use crate::pages::Rect;
use crate::resolve::Resolve;

use super::entries::{color_or, text_in};
use super::paint::op;
use super::text::{height_of, paragraphs, style_of, Quadding, Setting};
use super::Look;

/// The ink of a watermark without a `/C`: a light grey.
const INK: [f64; 3] = [0.75; 3];

/// `/Contents` along the diagonal of `rect` from its lower left to its upper
/// right, its lines centred on each other and on the middle of `rect`, as large
/// as the rectangle they fill, turned with them, goes in.
///
/// `None` for a watermark with no text, an empty `/C`, an entry that is
/// malformed, and text the face has no character for.
pub(super) fn watermark(
    doc: &dyn Resolve,
    annotation: &Dict,
    rect: Rect,
    look: &mut Look,
) -> Option<()> {
    let ink = color_or(doc, annotation, INK).ok()??;
    let text = text_in(doc, annotation, b"Contents").ok()??;
    let face = style_of(doc, annotation)?.face;
    if !face.draws(&text) {
        return None;
    }
    let mut lines: Vec<&str> = paragraphs(&text)
        .map(|line| line.trim_matches(' '))
        .collect();
    // A blank line at the head or the foot would push the words off the middle.
    let blank = lines.iter().take_while(|line| line.is_empty()).count();
    lines.drain(..blank);
    while lines.last().is_some_and(|line| line.is_empty()) {
        lines.pop();
    }

    // The lines' rectangle at a size of one, and the diagonal's direction.
    let (wide, high) = (
        lines
            .iter()
            .map(|line| face.width_at(line, 1.0))
            .fold(0.0, f64::max),
        height_of(lines.len()),
    );
    if wide <= 0.0 {
        return None;
    }
    let (width, height) = (rect.x1 - rect.x0, rect.y1 - rect.y0);
    let diagonal = (width * width + height * height).sqrt();
    let (cos, sin) = (width / diagonal, height / diagonal);
    let size = (width / (wide * cos + high * sin)).min(height / (wide * sin + high * cos));

    let out = &mut look.out;
    out.extend_from_slice(b"q\n");
    let (cx, cy) = ((rect.x0 + rect.x1) / 2.0, (rect.y0 + rect.y1) / 2.0);
    op(out, &[cos, sin, -sin, cos, cx, cy], b"cm");
    let (across, up) = (wide * size / 2.0, high * size / 2.0);
    let setting = Setting {
        face: &face,
        size,
        color: ink,
        quadding: Quadding::Centred,
    };
    let block = Rect {
        x0: -across,
        y0: -up,
        x1: across,
        y1: up,
    };
    setting.write(out, block, |each| {
        for line in &lines {
            if !each(line) {
                break;
            }
        }
    });
    out.extend_from_slice(b"Q\n");
    look.resource(b"Font", &face.name, face.resource);
    Some(())
}

#[cfg(test)]
mod tests {
    use super::super::tests::{content_of, helvetica_form};

    /// The words lie along the diagonal, centred, and their rectangle's corners
    /// touch `/Rect`: at sixty by eighty the diagonal rises four in five.
    #[test]
    fn a_watermark_lies_along_the_diagonal() {
        let doc = helvetica_form();
        let shown = |entries: &str| {
            content_of(
                &doc,
                &format!("<< /Subtype /Watermark /Rect [10 20 70 100] {entries} >>"),
            )
        };
        // DRAFT in Helvetica (AFM): 722 + 722 + 667 + 611 + 611.
        let wide = 3.333f64;
        let high = 1.1;
        let size = (60.0 / (wide * 0.6 + high * 0.8)).min(80.0 / (wide * 0.8 + high * 0.6));
        let four = |v: f64| {
            let text = format!("{v:.4}");
            text.trim_end_matches('0').trim_end_matches('.').to_owned()
        };
        let want = format!(
            "q\n0.6 0.8 -0.8 0.6 40 60 cm\nBT\n/Helv {} Tf\n0.75 0.75 0.75 rg\n{} TL\n\
             1 0 0 1 {} {} Tm\n(DRAFT) Tj\nET\nQ\n",
            four(size),
            four(1.15 * size),
            four(-wide * size / 2.0),
            four((high / 2.0 - 0.85) * size),
        );
        assert_eq!(shown("/Contents (DRAFT)"), Some(want.clone()));
        assert_eq!(
            shown("/Contents (\\n  DRAFT \\n\\n)"),
            Some(want.clone()),
            "what is blank at its head and foot is not its words"
        );
        assert_eq!(
            shown("/Contents (DRAFT) /C [1 0 0]"),
            Some(want.replace("0.75 0.75 0.75", "1 0 0"))
        );
        // A blank line between two is a line.
        let three = shown("/Contents (NO\\n\\nCOPY)").expect("it draws");
        assert_eq!(three.matches(" Tj").count(), 3);
        for entries in [
            "",
            "/Contents ()",
            "/Contents (  \\n )",
            "/Contents /DRAFT",
            "/Contents (DRAFT) /C []",
            "/Contents (DRAFT) /C [1 0]",
            "/Contents <FEFF4E2D>",
        ] {
            assert_eq!(shown(entries), None, "{entries} draws nothing");
        }
    }
}
