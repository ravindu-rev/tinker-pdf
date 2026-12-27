//! The calculator functions (7.10.5) that a gradient of a drawing and a colour line of a font's
//! glyph are both written with: which segment of its stops a position is in, and which position
//! of one period stands for it.

use tinker_pdf_cos::build::CalculatorOp;
use tinker_pdf_font::colr::Extend;

/// A calculator fragment folding the value on the stack, a position along a
/// ramp whose period is `[start, start + period]`, back into that period:
/// `repeat` starts the ramp again at every period and `reflect` runs it
/// backwards on every other one; `pad` folds nothing.
///
/// The one fold that an SVG gradient's spread (`[0, 1]`) and a `COLR` colour line's
/// extend (its first stop to its last, *Color lines*) are both written with. A
/// period of `[0, 1]` writes no
/// operator that would leave the value as it is, so a ramp over the gradient
/// vector folds in three operators.
pub(crate) fn fold(spread: Extend, start: f64, period: f64) -> Vec<CalculatorOp> {
    use CalculatorOp::{Number, Operator};
    let mut program = Vec::new();
    if spread == Extend::Pad {
        return program;
    }
    // x = (s − start) / period, in periods from the ramp's start.
    if start != 0.0 {
        program.extend([Number(start), Operator("sub")]);
    }
    if period != 1.0 {
        program.extend([Number(period), Operator("div")]);
    }
    match spread {
        // u = x − ⌊x⌋, in [0, 1).
        Extend::Repeat => program.extend([Operator("dup"), Operator("floor"), Operator("sub")]),
        // u = x − 2⌊x/2⌋, in [0, 2), and then 2 − u past one: the ramp
        // forwards on even periods and backwards on odd ones.
        Extend::Reflect => program.extend([
            Operator("dup"),
            Number(2.0),
            Operator("div"),
            Operator("floor"),
            Number(2.0),
            Operator("mul"),
            Operator("sub"),
            Operator("dup"),
            Number(1.0),
            Operator("gt"),
            CalculatorOp::If(vec![Number(2.0), Operator("exch"), Operator("sub")]),
        ]),
        Extend::Pad => {}
    }
    // And back from periods to the ramp's own positions.
    if period != 1.0 {
        program.extend([Number(period), Operator("mul")]);
    }
    if start != 0.0 {
        program.extend([Number(start), Operator("add")]);
    }
    program
}

/// A ramp's search over segments `[lo, hi)` of the stops at `offsets`, as a
/// binary search: one comparison per halving, so a ramp of a thousand stops
/// nests ten deep rather than a thousand — 7.10.5 has no `min`, no `max` and
/// no table, and a chain of `ifelse`s one per stop would pass this writer's
/// nesting limit at seventeen. A value below a segment's start goes left and
/// one at or above it right, so a value at two stops of one offset reaches the
/// segment after them, and a segment of no width is never reached.
///
/// Enters with the position on the stack; `segment(i)` is the program of
/// segment `i`, from stop `i` to stop `i + 1`, which takes the position and
/// leaves the ramp's outputs there. The search CSS ramps and `COLR` colour
/// lines share — each with its own segments.
pub(crate) fn bisect(
    offsets: &[f64],
    lo: usize,
    hi: usize,
    segment: &dyn Fn(usize) -> Vec<CalculatorOp>,
) -> Vec<CalculatorOp> {
    use CalculatorOp::{IfElse, Number, Operator};
    if hi <= lo + 1 {
        return segment(lo);
    }
    let middle = lo + (hi - lo) / 2;
    let split = offsets.get(middle).copied().unwrap_or(0.0);
    vec![
        Operator("dup"),
        Number(split),
        Operator("lt"),
        IfElse(
            bisect(offsets, lo, middle, segment),
            bisect(offsets, middle, hi, segment),
        ),
    ]
}
