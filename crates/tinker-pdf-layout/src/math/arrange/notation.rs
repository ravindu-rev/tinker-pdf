//! Fractions and radicals (MathML Core 3.3.2, 3.3.3).

use tinker_pdf_css::property::{Direction, MathStyle};

use super::operator::Grown;
use super::{put, row, Drawn, Engine, Ink, Laid, Size};
use crate::math::{MathElement, MathLength};
use crate::metrics::StretchAxis;
use crate::Refusal;

impl Engine<'_> {
    /// 3.3.2, a fraction: its numerator and its denominator, each as far from
    /// the baseline as the face states or as clears the bar between them.
    pub(super) fn fraction(&self, laid: &mut Laid<'_>, thickness: Option<MathLength>) -> Size {
        let constants = self.constants(&laid.style);
        let display = laid.node.style.math_style == MathStyle::Normal;
        let pick = |compact: f64, normal: f64| if display { normal } else { compact };
        let own = constants.fraction_rule_thickness;
        let bar = thickness
            .map_or(own, |length| length.resolve(laid.style.font_size, own))
            .max(0.0);
        let axis = constants.axis_height;
        let (above, below) = (laid.kids[0].item.size(), laid.kids[1].item.size());
        let (up, down) = if bar > 0.0 {
            let shift = pick(
                constants.fraction_numerator_shift_up,
                constants.fraction_numerator_display_style_shift_up,
            );
            let gap = pick(
                constants.fraction_numerator_gap_min,
                constants.fraction_num_display_style_gap_min,
            );
            let up = shift.max(axis + bar / 2.0 + gap + above.ink_descent);
            let shift = pick(
                constants.fraction_denominator_shift_down,
                constants.fraction_denominator_display_style_shift_down,
            );
            let gap = pick(
                constants.fraction_denominator_gap_min,
                constants.fraction_denom_display_style_gap_min,
            );
            (up, shift.max(bar / 2.0 + gap + below.ink_ascent - axis))
        } else {
            let up = pick(
                constants.stack_top_shift_up,
                constants.stack_top_display_style_shift_up,
            );
            let down = pick(
                constants.stack_bottom_shift_down,
                constants.stack_bottom_display_style_shift_down,
            );
            let least = pick(
                constants.stack_gap_min,
                constants.stack_display_style_gap_min,
            );
            let gap = (down - below.ink_ascent) + (up - above.ink_descent);
            let short = (least - gap).max(0.0);
            (up + short / 2.0, down + (short - short / 2.0))
        };
        let width = above.width.max(below.width);
        laid.centred = true;
        for (at, size, y) in [(0, above, -up), (1, below, down)] {
            put(laid, at, (width - size.width) / 2.0, y, width);
        }
        let mut ascent = (up + above.ascent).max(below.ascent - down);
        let mut descent = (above.descent - up).max(down + below.descent).max(0.0);
        if bar > 0.0 {
            ascent = ascent.max(axis + bar / 2.0);
            descent = descent.max(bar / 2.0 - axis);
            laid.ink.push(Ink {
                x: 0.0,
                y: bar / 2.0 - axis,
                width,
                drawn: Drawn::Rule(bar),
            });
        }
        Size::plain(width, ascent, descent)
    }

    /// 3.3.3, a radical: the row an `msqrt` holds or an `mroot`'s first child
    /// under its sign and bar, and an `mroot`'s index before it.
    pub(super) fn radical(&mut self, laid: &mut Laid<'_>, sign: char) -> Result<Size, Refusal> {
        if laid.node.element == MathElement::Root {
            let base = laid.kids[0].item.size();
            let radical = self.covered(laid, base, sign)?;
            Ok(self.degree(laid, radical))
        } else {
            self.stretch_row(laid, None)?;
            let base = row(laid);
            self.covered(laid, base, sign)
        }
    }

    /// 3.3.3.2, a radical's sign, grown to the height of what the radical
    /// covers, and the bar from it over `base`, which that is and whose children
    /// are moved past the sign.
    fn covered(&mut self, laid: &mut Laid<'_>, base: Size, sign: char) -> Result<Size, Refusal> {
        let constants = self.constants(&laid.style);
        let bar = constants.radical_rule_thickness;
        let gap = match laid.node.style.math_style {
            MathStyle::Normal => constants.radical_display_style_vertical_gap,
            MathStyle::Compact => constants.radical_vertical_gap,
        };
        let tall = bar + gap + base.ink_ascent + base.ink_descent;
        let own = self.facing(sign, &laid.style);
        let grown = self
            .grow(own, StretchAxis::Block, &laid.style, tall)
            .unwrap_or_else(|| Grown::own(own, self.glyph(own, &laid.style)));
        let glyph = grown.shaped.size;
        let extra = constants.radical_extra_ascender;
        let ascent = base.ascent.max(base.ink_ascent + gap + bar + extra);
        let descent = base
            .descent
            .max(glyph.ascent + glyph.descent + extra - ascent);
        // The bar's upper edge, which the sign hangs from.
        let top = extra - ascent;
        let (sign_x, base_x) = match laid.style.direction {
            Direction::Ltr => (0.0, glyph.width),
            Direction::Rtl => (base.width, 0.0),
        };
        for kid in &mut laid.kids {
            kid.x += base_x;
        }
        let hung = (sign_x, top + glyph.ascent);
        self.place(laid, &sign.to_string(), grown, hung)?;
        laid.ink.push(Ink {
            x: base_x,
            y: top + bar,
            width: base.width,
            drawn: Drawn::Rule(bar),
        });
        Ok(Size::plain(glyph.width + base.width, ascent, descent))
    }

    /// 3.3.3.3, a radical's index, the second child, in the crook of
    /// `radical`: the sign, and the bar over the first.
    fn degree(&self, laid: &mut Laid<'_>, radical: Size) -> Size {
        let constants = self.constants(&laid.style);
        let index = laid.kids[1].item.size();
        let before = constants.radical_kern_before_degree.max(0.0);
        let after = constants.radical_kern_after_degree.max(-index.width);
        let into = before + index.width + after;
        let width = into + radical.width;
        // How far the index's lower edge is above the baseline: so much of the
        // radical's height up from the radical's own.
        let raised = constants.radical_degree_bottom_raise_percent
            * (radical.ascent + radical.descent)
            - radical.descent;
        let radical_x = match laid.style.direction {
            Direction::Ltr => into,
            Direction::Rtl => 0.0,
        };
        laid.kids[0].x += radical_x;
        for ink in &mut laid.ink {
            ink.x += radical_x;
        }
        put(laid, 1, before, -(raised + index.descent), width);
        Size::plain(
            width,
            radical.ascent.max(raised + index.descent + index.ascent),
            radical.descent.max(-raised),
        )
    }
}
