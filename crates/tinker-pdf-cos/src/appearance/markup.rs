//! The text markups (12.5.6.10): a highlight, an underline, a strike-out and a
//! squiggly underline, over the quadrilaterals of the text they mark.

use crate::build::BlendMode;
use crate::object::Dict;
use crate::resolve::Resolve;

use super::entries::{blend_of, color_of, quads_of};
use super::paint::{dash, op, unit, Point};
use super::Look;

/// A highlight (12.5.6.10): each quad filled with `/C`, yellow without one,
/// under the blend mode that lets what is marked show through, unless the
/// annotation names the mode it is painted in.
pub(super) fn highlight(doc: &dyn Resolve, annotation: &Dict, look: &mut Look) -> Option<()> {
    let color = color_of(doc, annotation, b"C")
        .ok()?
        .unwrap_or([1.0, 1.0, 0.0]);
    let quads = quads_of(doc, annotation).ok()?;
    if quads.is_empty() {
        return None;
    }
    // A highlight that painted over the text would hide it, and Multiply is what
    // viewers use. A mode the annotation's own `/BM` names is applied by whoever
    // paints the appearance (ISO 32000-2, 12.5.5), so nothing is blended here
    // then: it would be blended twice.
    look.multiply = blend_of(doc, annotation) == BlendMode::Normal;
    let out = &mut look.out;
    if look.multiply {
        out.extend_from_slice(b"/GS0 gs\n");
    }
    op(out, &color, b"rg");
    for quad in quads {
        // Redrawn in path order — upper-left, upper-right,
        // lower-right, lower-left — from the spec's corner order.
        op(out, &[quad[0], quad[1]], b"m");
        op(out, &[quad[2], quad[3]], b"l");
        op(out, &[quad[6], quad[7]], b"l");
        op(out, &[quad[4], quad[5]], b"l");
        out.extend_from_slice(b"h\n");
    }
    out.extend_from_slice(b"f\n");
    Some(())
}

/// Where a line along marked text runs, in fractions of a quad's height above
/// its foot: under the text for an underline and through it for a strike-out,
/// so that both scale with the text they mark (12.5.6.10).
#[derive(Clone, Copy)]
pub(super) enum Ruled {
    Under,
    Through,
}

/// An underline or a strike-out (12.5.6.10): one line along each quad in `/C`,
/// black without one, which turns with the text it marks.
pub(super) fn ruled(
    doc: &dyn Resolve,
    annotation: &Dict,
    ruled: Ruled,
    out: &mut Vec<u8>,
) -> Option<()> {
    let color = color_of(doc, annotation, b"C")
        .ok()?
        .unwrap_or([0.0, 0.0, 0.0]);
    let quads = quads_of(doc, annotation).ok()?;
    if quads.is_empty() {
        return None;
    }
    let above = match ruled {
        Ruled::Under => 0.06,
        Ruled::Through => 0.42,
    };
    op(out, &color, b"RG");
    for quad in quads {
        // Of text that stands upright on the page the line reaches from one of the
        // quad's outer sides to the other, and of any other it is the quad's own.
        let turned = quad_frame(&quad).filter(|frame| frame.up != (0.0, 1.0));
        let (height, from, to) = match turned {
            Some(frame) => {
                let QuadFrame {
                    origin, along, up, ..
                } = frame;
                let (length, rise) = (frame.length, frame.height * above);
                let from = (origin.0 + up.0 * rise, origin.1 + up.1 * rise);
                let to = (from.0 + along.0 * length, from.1 + along.1 * length);
                (frame.height, from, to)
            }
            None => {
                let top = quad[1].max(quad[3]);
                let bottom = quad[5].min(quad[7]);
                let height = (top - bottom).abs();
                let y = bottom + height * above;
                (height, (quad[4].min(quad[0]), y), (quad[6].max(quad[2]), y))
            }
        };
        op(out, &[(height * 0.07).max(0.5)], b"w");
        op(out, &[from.0, from.1], b"m");
        op(out, &[to.0, to.1], b"l");
        out.extend_from_slice(b"S\n");
    }
    Some(())
}

/// A quad's own frame (12.5.6.10): its lower-left corner, the unit vector
/// along its baseline to the lower-right corner, the unit vector up its
/// side towards the upper-left corner, its length and its height. `None`
/// for a quad with no baseline or no height.
#[derive(Clone, Copy)]
pub(super) struct QuadFrame {
    pub(super) origin: Point,
    pub(super) along: Point,
    pub(super) up: Point,
    pub(super) length: f64,
    pub(super) height: f64,
}

impl QuadFrame {
    /// The frame to write text in: the same region, its height measured a
    /// quarter turn counter-clockwise from its baseline, as a font's is. In a
    /// quad whose upper corners are given below its lower ones the text stands
    /// on the edge that is the foot, rather than hanging mirrored from it.
    pub(super) fn upright(self) -> Self {
        let up = (0.0 - self.along.1, self.along.0 + 0.0);
        if up.0 * self.up.0 + up.1 * self.up.1 > 0.0 {
            return self;
        }
        Self {
            origin: (
                self.origin.0 + self.up.0 * self.height,
                self.origin.1 + self.up.1 * self.height,
            ),
            up,
            ..self
        }
    }
}

pub(super) fn quad_frame(quad: &[f64; 8]) -> Option<QuadFrame> {
    let origin = (quad[4], quad[5]);
    let (dx, dy) = (quad[6] - quad[4], quad[7] - quad[5]);
    let along = unit(dx, dy)?;
    let length = (dx * dx + dy * dy).sqrt();
    // A quarter turn counter-clockwise of the baseline, turned over when the
    // upper-left corner is on the other side of it, so that what is drawn
    // in the frame is always on the quad's side of its baseline.
    let mut up = (-along.1, along.0);
    let mut height = (quad[0] - origin.0) * up.0 + (quad[1] - origin.1) * up.1;
    if height < 0.0 {
        up = (-up.0, -up.1);
        height = -height;
    }
    // Adding zero turns a negative zero, which the frame's `cm` would write
    // as `-0`, into a zero.
    let (along, up) = ((along.0 + 0.0, along.1 + 0.0), (up.0 + 0.0, up.1 + 0.0));
    (height.is_finite() && height > 1e-9).then_some(QuadFrame {
        origin,
        along,
        up,
        length,
        height,
    })
}

/// A squiggly underline (12.5.6.10): a zigzag under each quad's text, in
/// `/C` — black when `/C` is absent or empty, the rule `Underline` follows
/// here.
///
/// Drawn in each quad's own frame, so a quad on rotated text gets a zigzag
/// along its own baseline. The zigzag's band runs from 3% to 3% + ⅙ of the
/// quad's height above the baseline, its strokes rise and fall at forty-five
/// degrees — so a tooth is twice as wide as the band is high — and they are
/// as thick as an underline's line.
///
/// It is drawn **without a vertex per tooth**. A quad is eight numbers, and
/// a loop over its teeth would let eight numbers ask for as much content as
/// their length over their height: a quad a kilometre long on a point of
/// text is a million teeth. Instead the band is clipped, and each set of
/// parallel strokes is the dashes of one line drawn across them — a line
/// running up and to the right, as wide as the band is long, whose dashes,
/// cut square across it, are the falling strokes; and one running down and
/// to the right for the rising ones. That is a constant number of operators
/// per quad whatever its length; how many dashes a line that long becomes
/// is the renderer's to bound, as it is for any dashed line.
///
/// The two lines are one path, each a subpath with the dashes from their
/// start (8.4.3.6): at a crest, where a rising stroke meets a falling one, the
/// zigzag is painted once, and is no darker there at an opacity under one.
///
/// The lines are diagonal in the quad's frame rather than straight under a
/// shear — which would make the same dashes with less arithmetic — because
/// a shear is not a similarity, and a renderer that strokes in device space
/// with one scale for the width squares every sheared dash back up into a
/// vertical bar. This engine strokes such a map in user space; the
/// construction is right under either.
pub(super) fn squiggly(doc: &dyn Resolve, annotation: &Dict, out: &mut Vec<u8>) -> Option<()> {
    const K: f64 = std::f64::consts::FRAC_1_SQRT_2;
    let color = color_of(doc, annotation, b"C")
        .ok()?
        .unwrap_or([0.0, 0.0, 0.0]);
    let frames: Vec<QuadFrame> = quads_of(doc, annotation)
        .ok()?
        .iter()
        .filter_map(quad_frame)
        .collect();
    if frames.is_empty() {
        return None;
    }
    op(out, &color, b"RG");
    for frame in frames {
        let (length, h) = (frame.length, frame.height);
        let band = h / 6.0;
        let (low, high) = (h * 0.03, h * 0.03 + band);
        // Strokes at forty-five degrees a tooth's half-width apart, measured
        // along the band, are `band * sqrt 2` apart measured across them.
        let period = band * std::f64::consts::SQRT_2;
        // Never so thick that the gap between two strokes closes.
        let thickness = (h * 0.07).max(0.5).min(period / 2.0);
        // Wide enough that every dash crosses the whole band at any point
        // along it.
        let width = std::f64::consts::SQRT_2 * (length + band);
        let (cx, cy) = (length / 2.0, (low + high) / 2.0);

        out.extend_from_slice(b"q\n");
        let QuadFrame {
            origin, along, up, ..
        } = frame;
        op(
            out,
            &[along.0, along.1, up.0, up.1, origin.0, origin.1],
            b"cm",
        );
        op(out, &[0.0, low, length, band], b"re");
        out.extend_from_slice(b"W n\n");
        op(out, &[width], b"w");
        dash(out, &[thickness, period - thickness], 0.0);

        // The falling strokes lie along x + y = low + 2k * band, so the
        // line runs along (1, 1), measured by s = (x + y) / sqrt 2, through
        // the band's centre; its first dash is centred on the stroke that
        // reaches the baseline at x = 0.
        let across = (cy - cx) * K;
        let (s0, s1) = (low * K - thickness / 2.0, (length + high) * K + period);
        op(out, &[(s0 - across) * K, (s0 + across) * K], b"m");
        op(out, &[(s1 - across) * K, (s1 + across) * K], b"l");
        // The rising strokes lie along x - y = 2k * band - low: the line
        // runs along (1, -1), measured by u = (x - y) / sqrt 2, its first
        // dash centred on the stroke that rises from the baseline at x = 0.
        let across = (cx + cy) * K;
        let (u0, u1) = (-low * K - thickness / 2.0, (length - low) * K + period);
        op(out, &[(u0 + across) * K, (across - u0) * K], b"m");
        op(out, &[(u1 + across) * K, (across - u1) * K], b"l");
        out.extend_from_slice(b"S\nQ\n");
    }
    Some(())
}
