//! Scripts beside a base, and limits and accents under and over one (MathML
//! Core 3.4).

use tinker_pdf_css::property::{MathShift, MathStyle};

use super::{put, Engine, Item, Laid, Size, Stretch};
use crate::math::MathElement;
use crate::metrics::{MathConstants, StretchAxis};
use crate::Refusal;

/// How far beside its base a script is moved for the base's italic correction:
/// a large operator's subscript is brought back under it, and any other base's
/// superscript is moved out past its lean.
#[derive(Clone, Copy)]
struct Corrections {
    sub: f64,
    sup: f64,
}

impl Corrections {
    fn of(base: &Item<'_>) -> Corrections {
        let italic = base.size().italic;
        if base.core().is_some_and(|core| core.largeop) {
            Corrections {
                sub: -italic,
                sup: 0.0,
            }
        } else {
            Corrections {
                sub: 0.0,
                sup: italic,
            }
        }
    }
}

/// How far a subscript's baseline is below its base's, and a superscript's
/// above it (3.4.1.2 to 3.4.1.4).
#[derive(Clone, Copy, Default)]
struct Shifts {
    sub: f64,
    sup: f64,
}

impl Shifts {
    fn of(
        constants: &MathConstants,
        base: Size,
        sub: Option<Size>,
        sup: Option<Size>,
        cramped: bool,
    ) -> Shifts {
        let mut out = Shifts::default();
        if let Some(sub) = sub {
            out.sub = constants
                .subscript_shift_down
                .max(sub.ink_ascent - constants.subscript_top_max)
                .max(constants.subscript_baseline_drop_min + base.ink_descent);
        }
        if let Some(sup) = sup {
            let own = if cramped {
                constants.superscript_shift_up_cramped
            } else {
                constants.superscript_shift_up
            };
            out.sup = own
                .max(constants.superscript_bottom_min + sup.ink_descent)
                .max(base.ink_ascent - constants.superscript_baseline_drop_max);
        }
        let (Some(sub), Some(sup)) = (sub, sup) else {
            return out;
        };
        // The gap between the two, which is opened by raising the superscript
        // as far as it may be and then by lowering the subscript.
        let least = constants.sub_superscript_gap_min;
        let short = |shifts: &Shifts| {
            least - ((shifts.sub - sub.ink_ascent) + (shifts.sup - sup.ink_descent))
        };
        if short(&out) > 0.0 {
            let room =
                constants.superscript_bottom_max_with_subscript - (out.sup - sup.ink_descent);
            out.sup += room.min(short(&out)).max(0.0);
            out.sub += short(&out).max(0.0);
        }
        out
    }

    /// An ascent and a descent that hold a pair of scripts too.
    fn around(self, extent: (f64, f64), sub: Option<Size>, sup: Option<Size>) -> (f64, f64) {
        let (mut ascent, mut descent) = extent;
        if let Some(sub) = sub {
            ascent = ascent.max(sub.ascent - self.sub);
            descent = descent.max(sub.descent + self.sub);
        }
        if let Some(sup) = sup {
            ascent = ascent.max(sup.ascent + self.sup);
            descent = descent.max(sup.descent - self.sup);
        }
        (ascent, descent)
    }
}

impl Engine<'_> {
    /// 3.4.1, a subscript, a superscript or both beside the first child, each
    /// by its place among the children.
    pub(super) fn scripts(
        &self,
        laid: &mut Laid<'_>,
        sub: Option<usize>,
        sup: Option<usize>,
    ) -> Size {
        let constants = self.constants(&laid.style);
        let base = laid.kids[0].item.size();
        let beside = Corrections::of(&laid.kids[0].item);
        let cramped = laid.node.style.math_shift == MathShift::Compact;
        let size = |at: Option<usize>| at.map(|at| laid.kids[at].item.size());
        let (below, above) = (size(sub), size(sup));
        let shifts = Shifts::of(&constants, base, below, above, cramped);
        let (ascent, descent) = shifts.around((base.ascent, base.descent), below, above);
        let sub_x = base.width + beside.sub;
        let sup_x = base.width + beside.sup;
        let ends = below
            .map(|sub| sub_x + sub.width)
            .into_iter()
            .chain(above.map(|sup| sup_x + sup.width));
        let width = ends.fold(f64::NEG_INFINITY, f64::max) + constants.space_after_script;
        put(laid, 0, 0.0, 0.0, width);
        if let Some(at) = sub {
            put(laid, at, sub_x, shifts.sub, width);
        }
        if let Some(at) = sup {
            put(laid, at, sup_x, -shifts.sup, width);
        }
        Size::plain(width, ascent, descent)
    }

    /// 3.4.2, a script under the first child, over it or both, each its place
    /// among the children and whether it is an accent. An operator whose
    /// limits move has them beside it where the formula is not displayed.
    pub(super) fn limits(
        &mut self,
        laid: &mut Laid<'_>,
        stretch: Option<Stretch>,
        under: Option<(usize, bool)>,
        over: Option<(usize, bool)>,
    ) -> Result<Size, Refusal> {
        let core = laid.kids[0].item.core().copied();
        let compact = laid.node.style.math_style == MathStyle::Compact;
        if compact && core.is_some_and(|core| core.movablelimits) {
            self.stretch_first(laid, stretch)?;
            return Ok(self.scripts(laid, under.map(|(at, _)| at), over.map(|(at, _)| at)));
        }
        self.stretch_stack(laid, stretch)?;
        let constants = self.constants(&laid.style);
        let base = laid.kids[0].item.size();
        let large = core.is_some_and(|core| core.largeop);
        let arrow = core.is_some_and(|core| core.stretchy && core.axis == StretchAxis::Inline);
        let slant = if large { base.italic / 2.0 } else { 0.0 };

        // Each box's inline-start edge from the middle of the base, and how
        // far its baseline is below the base's.
        let mut places = [(0, -base.width / 2.0, 0.0); 3];
        let mut start = -base.width / 2.0;
        let mut end = base.width / 2.0;
        let (mut ascent, mut descent) = (base.ascent, base.descent);
        if let Some((at, accent)) = under {
            let script = laid.kids[at].item.size();
            let x = -script.width / 2.0 - slant;
            let (shift, extra) = if large {
                let gap = constants.lower_limit_gap_min + script.ascent;
                (constants.lower_limit_baseline_drop_min.max(gap), 0.0)
            } else if arrow {
                let gap = constants.stretch_stack_gap_above_min + script.ascent;
                (constants.stretch_stack_bottom_shift_down.max(gap), 0.0)
            } else {
                let gap = if accent {
                    0.0
                } else {
                    constants.underbar_vertical_gap
                };
                (gap + script.ink_ascent, constants.underbar_extra_descender)
            };
            let y = base.ink_descent + shift;
            places[1] = (at, x, y);
            start = start.min(x);
            end = end.max(x + script.width);
            ascent = ascent.max(script.ascent - y);
            descent = descent.max(script.descent + y + extra);
        }
        if let Some((at, accent)) = over {
            let script = laid.kids[at].item.size();
            let x = slant - script.accent.unwrap_or(script.width / 2.0);
            let (shift, extra) = if large {
                let gap = constants.upper_limit_gap_min + script.descent;
                (constants.upper_limit_baseline_rise_min.max(gap), 0.0)
            } else if arrow {
                let gap = constants.stretch_stack_gap_below_min + script.descent;
                (constants.stretch_stack_top_shift_up.max(gap), 0.0)
            } else {
                let gap = if accent {
                    (constants.accent_base_height - base.ascent).max(0.0)
                } else {
                    constants.overbar_vertical_gap
                };
                (gap + script.ink_descent, constants.overbar_extra_ascender)
            };
            let y = -(base.ink_ascent + shift);
            places[2] = (at, x, y);
            start = start.min(x);
            end = end.max(x + script.width);
            ascent = ascent.max(script.ascent - y + extra);
            descent = descent.max(script.descent + y);
        }
        let width = end - start;
        laid.centred = true;
        for (at, x, y) in places {
            put(laid, at, x - start, y, width);
        }
        Ok(Size::plain(width, ascent, descent))
    }

    /// 3.4.3.1, pairs of a subscript and a superscript after the first child
    /// and, past an `mprescripts`, before it.
    pub(super) fn multiscripts(&self, laid: &mut Laid<'_>) -> Size {
        let constants = self.constants(&laid.style);
        let base = laid.kids[0].item.size();
        let beside = Corrections::of(&laid.kids[0].item);
        let cramped = laid.node.style.math_shift == MathShift::Compact;
        let count = laid.kids.len();
        let divider = divider(laid);
        let divide = divider.unwrap_or(count);
        let size = |at: usize| laid.kids[at].item.size();
        let pairs = |from: usize, to: usize| {
            (from..to)
                .step_by(2)
                .map(|at| (at, size(at), size(at + 1)))
                .collect::<Vec<_>>()
        };
        let after = pairs(1, divide);
        let before = pairs(divide.saturating_add(1), count);
        let space = constants.space_after_script;

        let mut shifts = Shifts::default();
        for (_, sub, sup) in after.iter().chain(&before) {
            let own = Shifts::of(&constants, base, Some(*sub), Some(*sup), cramped);
            shifts.sub = shifts.sub.max(own.sub);
            shifts.sup = shifts.sup.max(own.sup);
        }
        let mut reach = (base.ascent, base.descent);
        for (_, sub, sup) in after.iter().chain(&before) {
            reach = shifts.around(reach, Some(*sub), Some(*sup));
        }

        // Each child's offset from the inline-start edge.
        let mut offsets = Vec::with_capacity(count);
        let mut at_offset = 0.0;
        for (at, sub, sup) in &before {
            at_offset += space;
            let widest = sub.width.max(sup.width);
            offsets.push((*at, at_offset + widest - sub.width, shifts.sub));
            offsets.push((*at + 1, at_offset + widest - sup.width, -shifts.sup));
            at_offset += widest;
        }
        offsets.push((0, at_offset, 0.0));
        offsets.extend(divider.map(|at| (at, at_offset, 0.0)));
        at_offset += base.width;
        let mut width = at_offset;
        for (at, sub, sup) in &after {
            let (sub_x, sup_x) = (at_offset + beside.sub, at_offset + beside.sup);
            offsets.push((*at, sub_x, shifts.sub));
            offsets.push((*at + 1, sup_x, -shifts.sup));
            let end = (sub_x + sub.width).max(sup_x + sup.width);
            width = width.max(end + space);
            at_offset += sub.width.max(sup.width) + space;
        }
        for (at, offset, y) in offsets {
            put(laid, at, offset, y, width);
        }
        Size::plain(width, reach.0, reach.1)
    }
}

/// The place of an `mmultiscripts`' `mprescripts` among its children.
fn divider(laid: &Laid<'_>) -> Option<usize> {
    laid.kids.iter().position(|kid| is_prescripts(&kid.item))
}

fn is_prescripts(item: &Item<'_>) -> bool {
    matches!(item, Item::Math(laid) if laid.node.element == MathElement::Prescripts)
}

/// Whether an `mmultiscripts` is valid (3.4.3): a base, pairs of scripts, and
/// at most one `mprescripts`, with pairs after it.
pub(super) fn are_paired(laid: &Laid<'_>) -> bool {
    let count = laid.kids.len();
    let divider = divider(laid);
    let end = divider.unwrap_or(count);
    let again = |at: usize| {
        laid.kids[at + 1..]
            .iter()
            .any(|kid| is_prescripts(&kid.item))
    };
    end % 2 == 1 && divider.is_none_or(|at| (count - at) % 2 == 1 && !again(at))
}
