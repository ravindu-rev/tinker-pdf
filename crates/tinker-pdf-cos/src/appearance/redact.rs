//! A redaction (12.5.6.23), by the design `docs/design/annotation-looks.md`
//! states: the mark a reviewer sees while the content is still there, and the
//! overlay that stands in its place once it is gone.

use crate::object::{Dict, Object};
use crate::pages::Rect;
use crate::resolve::Resolve;

use super::entries::{color_of, color_or, flag_in, quads_of, text_in, Malformed};
use super::markup::{quad_frame, QuadFrame};
use super::paint::{contrast, op, Point};
use super::text::{has_words, size_for, style_of, Quadding, Setting, LEADING};
use super::Look;

/// The ink of a mark without a `/C`: a red.
const INK: [f64; 3] = [0.85, 0.10, 0.10];
/// The mark's rule, in units of user space, on a region ten times as high.
const RULE: f64 = 1.0;
/// How many characters an overlay writes at most, over all its regions: a page
/// of small print several times over. `/Repeat` asks for as many as a region
/// has room for, which is a ratio of two numbers and not the size of anything
/// in the file.
const MOST: usize = 65_536;

/// One region a redaction names, as the corners of its outline — the lower left
/// of its text first and then counter-clockwise — and in its own frame.
struct Region {
    outline: [Point; 4],
    frame: QuadFrame,
}

impl Region {
    /// The region a quad is, or `None` for one that encloses nothing.
    fn of(quad: &[f64; 8]) -> Option<Self> {
        let [ulx, uly, urx, ury, llx, lly, lrx, lry] = *quad;
        Some(Self {
            outline: [(llx, lly), (lrx, lry), (urx, ury), (ulx, uly)],
            frame: quad_frame(quad)?,
        })
    }

    fn trace(&self, out: &mut Vec<u8>) {
        let [first, rest @ ..] = &self.outline;
        op(out, &[first.0, first.1], b"m");
        for corner in rest {
            op(out, &[corner.0, corner.1], b"l");
        }
        out.extend_from_slice(b"h\n");
    }
}

/// The regions a redaction removes: each of its `/QuadPoints`, or all of `rect`
/// where it has none (Table 192).
fn regions(doc: &dyn Resolve, redaction: &Dict, rect: Rect) -> Result<Vec<Region>, Malformed> {
    let mut quads = quads_of(doc, redaction)?;
    if quads.is_empty() {
        let Rect { x0, y0, x1, y1 } = rect;
        quads.push([x0, y1, x1, y1, x0, y0, x1, y0]);
    }
    Ok(quads.iter().filter_map(Region::of).collect())
}

/// The mark: each region outlined in `/C`, just inside its edges, and crossed
/// from corner to corner. Nothing is filled, so what would be removed is still
/// there to read.
///
/// `None` for an empty `/C`, an entry that is malformed, and regions that all
/// enclose nothing.
pub(super) fn mark(
    doc: &dyn Resolve,
    annotation: &Dict,
    rect: Rect,
    out: &mut Vec<u8>,
) -> Option<()> {
    let ink = color_or(doc, annotation, INK).ok()??;
    let regions = regions(doc, annotation, rect).ok()?;
    if regions.is_empty() {
        return None;
    }
    op(out, &ink, b"RG");
    for region in regions {
        let rule = (region.frame.length.min(region.frame.height) / 10.0).min(RULE);
        // Clipped to the region, a stroke along its outline shows its inner
        // half, whatever the region's shape.
        out.extend_from_slice(b"q\n");
        region.trace(out);
        out.extend_from_slice(b"W n\n");
        region.trace(out);
        op(out, &[2.0 * rule], b"w");
        out.extend_from_slice(b"S\n");
        op(out, &[rule / 2.0], b"w");
        let [a, b, c, d] = region.outline;
        for (from, to) in [(a, c), (b, d)] {
            op(out, &[from.0, from.1], b"m");
            op(out, &[to.0, to.1], b"l");
        }
        out.extend_from_slice(b"S\nQ\n");
    }
    Some(())
}

/// What stands over the regions of `redaction` once their content is gone:
/// `/RO` where there is one, its origin at the lower left of `rect`, and
/// otherwise each region filled with `/IC` and `/OverlayText` set over it.
///
/// `None` where the entries leave the regions bare, for one that is malformed,
/// and for text the face has no character for.
pub(super) fn overlay(doc: &dyn Resolve, redaction: &Dict, rect: Rect) -> Option<Look> {
    let mut look = Look::default();
    // Table 192: every other entry is ignored where there is an `/RO`.
    if let Some(over) = redaction.get(doc.intern(b"RO")) {
        if !doc.resolve(over).is_null() {
            return drawn_over(doc, over, rect, look);
        }
    }

    let fill = color_of(doc, redaction, b"IC").ok()?;
    let text = text_in(doc, redaction, b"OverlayText")
        .ok()?
        .unwrap_or_default();
    let repeated = flag_in(doc, redaction, b"Repeat").ok()?;
    let quadding = Quadding::of(doc, redaction).ok()?;
    let regions = regions(doc, redaction, rect).ok()?;
    if let Some(fill) = fill.filter(|_| !regions.is_empty()) {
        op(&mut look.out, &fill, b"rg");
        // Each filled on its own: two that overlap and go round opposite ways
        // would leave a hole where they meet.
        for region in &regions {
            region.trace(&mut look.out);
            look.out.extend_from_slice(b"f\n");
        }
    }
    if has_words(&text) {
        let style = style_of(doc, redaction)?;
        let face = &style.face;
        let once = face.text(&text)?;
        let color = style.color.unwrap_or_else(|| contrast(fill));
        let mut left = MOST;
        for region in &regions {
            let QuadFrame {
                origin,
                along,
                up,
                length,
                height,
            } = region.frame.upright();
            let setting = Setting {
                face,
                size: size_for(style.size, height, |size, each| {
                    face.wrap(&once, size, length, each);
                }),
                color,
                quadding,
            };
            let again = if repeated {
                let content = filling(&text, left, |content| {
                    let mut lines = 0usize;
                    let mut full = false;
                    let Some(content) = face.text(content) else {
                        return true;
                    };
                    face.wrap(&content, setting.size, length, &mut |_| {
                        // A line that begins below the region.
                        full = lines as f64 * LEADING * setting.size > height + setting.size;
                        lines += 1;
                        !full
                    });
                    full
                });
                Some(face.text(&content)?)
            } else {
                None
            };
            let content = again.as_ref().unwrap_or(&once);
            let out = &mut look.out;
            out.extend_from_slice(b"q\n");
            region.trace(out);
            out.extend_from_slice(b"W n\n");
            op(
                out,
                &[along.0, along.1, up.0, up.1, origin.0, origin.1],
                b"cm",
            );
            let frame = Rect {
                x0: 0.0,
                y0: 0.0,
                x1: length,
                y1: height,
            };
            setting.write(out, frame, |each| {
                face.wrap(content, setting.size, length, &mut |line| {
                    let characters = line.text.chars().count().max(1);
                    if characters > left {
                        left = 0;
                        return false;
                    }
                    left -= characters;
                    each(line)
                });
            });
            out.extend_from_slice(b"Q\n");
            if left == 0 {
                break;
            }
        }
        face.finish(&mut look)?;
    }
    (!look.out.is_empty()).then_some(look)
}

/// The overlay a redaction names, the form XObject `over` (Table 192, `/RO`),
/// its origin at the lower left of `rect`.
fn drawn_over(doc: &dyn Resolve, over: &Object, rect: Rect, mut look: Look) -> Option<Look> {
    // A stream is an object of its own (7.3.8), so what names one is a
    // reference.
    over.as_objref()?;
    let form = doc.resolve(over);
    let subtype = doc.resolve_key(form.as_dict()?, doc.intern(b"Subtype"));
    if subtype.as_name() != Some(doc.intern(b"Form")) {
        return None;
    }
    look.out.extend_from_slice(b"q\n");
    op(
        &mut look.out,
        &[1.0, 0.0, 0.0, 1.0, rect.x0, rect.y0],
        b"cm",
    );
    look.out.extend_from_slice(b"/RO Do\nQ\n");
    look.resource(b"XObject", b"RO", over.clone());
    Some(look)
}

/// `text` written again after a space, over and over, until `full` says it has
/// more than a region holds, or `most` characters are written.
///
/// Twice as many characters are tried each time too few are, so all the trying
/// costs about as much as what is kept.
fn filling(text: &str, most: usize, full: impl Fn(&str) -> bool) -> String {
    let mut characters = text.chars().count().saturating_mul(2).max(256).min(most);
    loop {
        let content: String = text
            .chars()
            .chain(std::iter::once(' '))
            .cycle()
            .take(characters)
            .collect();
        if characters == most || full(&content) {
            return content;
        }
        characters = characters.saturating_mul(2).min(most);
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{content_of, form_doc, helvetica_form, parsed};
    use super::super::{redaction_overlay, synthesize};
    use super::*;
    use crate::doc::CosDocument;
    use crate::name::Name;

    const RECT: Rect = Rect {
        x0: 10.0,
        y0: 20.0,
        x1: 110.0,
        y1: 60.0,
    };

    fn marked(doc: &CosDocument, entries: &str) -> Option<String> {
        content_of(
            doc,
            &format!("<< /Subtype /Redact /Rect [10 20 110 60] {entries} >>"),
        )
    }

    fn left(doc: &CosDocument, entries: &str) -> Option<String> {
        redaction_overlay(doc, &parsed(doc, &format!("<< {entries} >>")), RECT)
            .map(|drawn| String::from_utf8_lossy(&drawn.form.data).into_owned())
    }

    /// The mark outlines and crosses each region, and fills none: all of
    /// `/Rect`, or each quad, a rule a unit thick or a tenth of what is lower.
    #[test]
    fn a_mark_outlines_and_crosses_each_region() {
        let doc = helvetica_form();
        assert_eq!(
            marked(&doc, "/IC [0 0 0] /OverlayText (gone)").as_deref(),
            Some(
                "0.85 0.1 0.1 RG\nq\n\
                 10 20 m\n110 20 l\n110 60 l\n10 60 l\nh\nW n\n\
                 10 20 m\n110 20 l\n110 60 l\n10 60 l\nh\n2 w\nS\n\
                 0.5 w\n10 20 m\n110 60 l\n110 20 m\n10 60 l\nS\nQ\n"
            )
        );
        // Two quads, one of them five high and round its outline, and one that
        // encloses nothing.
        let quads = "/QuadPoints [20 50 60 50 20 30 60 30 70 30 90 30 90 35 70 35 5 5 5 5 5 5 5 5]";
        let content = marked(&doc, &format!("/C [0 0 1] {quads}")).expect("a mark draws");
        assert!(content.starts_with("0 0 1 RG\nq\n20 30 m\n60 30 l\n60 50 l\n20 50 l\nh\n"));
        assert!(content.contains("\n2 w\n") && content.contains("\n70 30 m\n90 30 l\n"));
        assert!(content.contains("\n1 w\n") && content.contains("\n0.25 w\n"));
        assert_eq!(content.matches("W n\n").count(), 2, "{content}");
        for entries in [
            "/C []",
            "/C [1 0]",
            "/QuadPoints [1 2 3]",
            "/QuadPoints [5 5 5 5 5 5 5 5]",
        ] {
            assert_eq!(marked(&doc, entries), None, "{entries} is no mark");
        }
    }

    /// What is left is each region in `/IC` with its text over it, or nothing.
    #[test]
    fn an_overlay_fills_its_regions_and_says_its_text() {
        let doc = helvetica_form();
        assert_eq!(
            left(&doc, "/IC [0 0 0]").as_deref(),
            Some("0 0 0 rg\n10 20 m\n110 20 l\n110 60 l\n10 60 l\nh\nf\n")
        );
        // Over a black region in no colour the form or the annotation names,
        // white; at no size, the largest that fits.
        let content = left(&doc, "/IC [0] /OverlayText (gone)").expect("an overlay");
        assert!(content.ends_with(
            "h\nW n\n1 0 0 1 10 20 cm\nBT\n/Helv 12 Tf\n1 1 1 rg\n13.8 TL\n\
             1 0 0 1 0 29.8 Tm\n(gone) Tj\nET\nQ\n"
        ));
        let content = left(
            &doc,
            "/OverlayText (gone) /DA (/Helv 20 Tf 0 1 0 rg) /Q 2 \
             /QuadPoints [50 20 50 60 60 20 60 60 20 30 40 30 20 40 40 40]",
        )
        .expect("an overlay");
        // Up the page in the first quad; and in the second, whose upper corners
        // are below its lower ones, the right way up on the edge that is lower.
        // `gone` is 556 four times over, 44.48 at twenty.
        assert!(content.contains("\n0 1 -1 0 60 20 cm\nBT\n/Helv 20 Tf\n0 1 0 rg\n"));
        assert!(content.contains("\n1 0 0 1 20 30 cm\nBT\n/Helv 20 Tf\n0 1 0 rg\n"));
        for entries in [
            "",
            "/OverlayText ( )",
            "/IC [1 0]",
            "/IC [0] /OverlayText /gone",
            "/IC [0] /Repeat 1",
            "/IC [0] /Q 3",
            "/IC [0] /OverlayText (gone) /DA (/Helv x Tf)",
            "/IC [0] /OverlayText <FEFF0100>",
        ] {
            assert_eq!(left(&doc, entries), None, "{entries} leaves nothing");
        }
    }

    /// Repeated, the text goes on until it fills the region: as many as go on a
    /// line, with a space between, and as many lines as begin inside it.
    #[test]
    fn a_repeated_overlay_fills_its_region() {
        let doc = helvetica_form();
        let entries = "/OverlayText (gone) /DA (/Helv 10 Tf) /Repeat true";
        let content = left(&doc, entries).expect("an overlay");
        // `gone` is 22.24 wide at ten and a space 2.78: four of them and three
        // spaces are 97.3 across a region a hundred wide. The baselines are 8.5
        // down and 11.5 apart, and the last line that begins above the foot of
        // a region forty high is the fourth.
        assert_eq!(
            content.matches("(gone gone gone gone) Tj").count(),
            4,
            "{content}"
        );
        assert_eq!(content.matches(" Tj").count(), 4);
        assert_eq!(
            left(&doc, &entries.replace("true", "false"))
                .expect("an overlay")
                .matches(" Tj")
                .count(),
            1
        );
        // A size that asks for more lines than there is ink for stops where the
        // design says, over all the regions together.
        let quads = "/QuadPoints [10 60 110 60 10 20 110 20 10 60 110 60 10 20 110 20]";
        let content = left(
            &doc,
            &format!("{} {quads}", entries.replace("10 Tf", "0.01 Tf")),
        )
        .expect("an overlay");
        let written: usize = content
            .lines()
            .filter_map(|line| line.strip_suffix(") Tj"))
            .map(|line| line.len() - 1)
            .sum();
        assert!(written <= MOST && written > MOST - 40_000, "{written}");
    }

    /// `/RO` comes before every other entry, its origin at the lower left of
    /// the rectangle, and one that is not a form is no overlay.
    #[test]
    fn an_overlay_form_stands_at_the_rectangles_corner() {
        let doc = form_doc(
            "",
            &[
                "<< /Type /XObject /Subtype /Form /BBox [0 0 9 9] >>",
                "<< /Type /XObject /Subtype /Image >>",
            ],
        );
        let entries = "/IC [0] /OverlayText (gone) /Repeat 7";
        let dict = parsed(&doc, &format!("<< /RO 4 0 R {entries} >>"));
        let form = redaction_overlay(&doc, &dict, RECT)
            .expect("an overlay")
            .form;
        assert_eq!(form.data, b"q\n1 0 0 1 10 20 cm\n/RO Do\nQ\n");
        let named = form
            .dict
            .get_dict(Name::RESOURCES)
            .and_then(|r| r.get_dict(doc.intern(b"XObject")))
            .and_then(|x| x.get_ref(doc.intern(b"RO")));
        assert_eq!(named.map(|r| r.num), Some(4));
        for other in ["5 0 R", "(form)", "<< /Subtype /Form >>"] {
            assert_eq!(left(&doc, &format!("/RO {other} /IC [0]")), None, "{other}");
        }
        assert!(
            left(&doc, "/RO null /IC [0]").is_some(),
            "a null one is none"
        );
    }

    /// A rectangle a caller hands over that is none has nothing left in it.
    #[test]
    fn an_overlay_needs_a_rectangle() {
        let doc = helvetica_form();
        let dict = parsed(&doc, "<< /IC [0] /OverlayText (gone) >>");
        let x1 = [10.0, 5.0, f64::NAN, f64::INFINITY, 1e39];
        for rect in x1.map(|x1| Rect { x1, ..RECT }) {
            assert!(redaction_overlay(&doc, &dict, rect).is_none(), "{rect:?}");
        }
    }

    /// The mark is at the annotation's opacity and what is left is not: it is
    /// the page's, whoever's mark it was.
    #[test]
    fn an_overlay_is_at_no_annotations_opacity() {
        let doc = helvetica_form();
        let dict = parsed(
            &doc,
            "<< /Subtype /Redact /Rect [10 20 110 60] /IC [0] /CA 0.5 >>",
        );
        let mark = synthesize(&doc, &dict).expect("a mark");
        assert!(mark.form.data.starts_with(b"/GS0 gs\n"));
        let left = redaction_overlay(&doc, &dict, RECT).expect("an overlay");
        assert!(left.form.data.starts_with(b"0 0 0 rg\n"));
    }
}
