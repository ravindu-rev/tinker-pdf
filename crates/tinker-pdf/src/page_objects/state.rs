//! The matrix, the colours, the blend mode and the dash of an object that is no
//! text: its operators drawn between a `q` and its `Q`, behind the operators
//! that set what changed, so nothing drawn after it sees the change; and all of
//! that in the layer it is put in.

use tinker_pdf_content::objects::{ObjectKind, PathObject};
use tinker_pdf_content::{is_device_space, write_operation, FontSource, Matrix, Token};
use tinker_pdf_cos::ObjRef;

use super::parameters::{Parameter, Parameters};
use super::remove::neighbours;
use super::rewrite::{write_matrix, Rewrite};
use super::scope::Scope;
use super::{EditError, ObjectColor, ObjectPaint, PageObject};
use crate::resources::PageResources;
use crate::{BlendMode, DocumentEditor};

/// What an edit list asks to be changed of one object's state.
#[derive(Clone, Debug, Default)]
pub(super) struct Change {
    pub(super) matrix: Option<Matrix>,
    pub(super) fill: Option<ObjectColor>,
    pub(super) stroke: Option<ObjectColor>,
    pub(super) blend: Option<BlendMode>,
    pub(super) dash: Option<(Vec<f64>, f64)>,
    /// The layer it is put in, which is no part of its state.
    pub(super) layer: Option<ObjRef>,
}

impl Change {
    /// Leaves out what the object already is, which is then no change; but for
    /// `above`, whose values the object takes from a form's surroundings and the
    /// same list changes there.
    pub(super) fn settle(&mut self, object: &PageObject, above: Parameters) {
        let [a, b, c, d, e, f] = object.matrix;
        let ctm = Matrix { a, b, c, d, e, f };
        self.matrix = self.matrix.filter(|asked| *asked != ctm);
        let other = |asked: &ObjectColor, now: &ObjectPaint, parameter: Parameter| {
            above.has(parameter) || plain(asked) != plain(&now.color)
        };
        self.fill = self
            .fill
            .take()
            .filter(|asked| other(asked, &object.fill, Parameter::Fill));
        self.stroke = self
            .stroke
            .take()
            .filter(|asked| other(asked, &object.stroke, Parameter::Stroke));
        self.blend = self
            .blend
            .filter(|asked| above.has(Parameter::Blend) || *asked != object.blend);
        let line = &object.line;
        self.dash = self.dash.take().filter(|(dashes, phase)| {
            // Of no dash the phase is nothing (8.4.3.6).
            let solid = dashes.is_empty() && line.dashes.is_empty();
            let same = solid || (*dashes == line.dashes && *phase == line.dash_phase);
            above.has(Parameter::Line) || !same
        });
    }

    pub(super) fn is_empty(&self) -> bool {
        self.sets_nothing() && self.layer.is_none()
    }

    /// Whether the state it is drawn in stays as it is.
    pub(super) fn sets_nothing(&self) -> bool {
        self.matrix.is_none()
            && self.fill.is_none()
            && self.stroke.is_none()
            && self.blend.is_none()
            && self.dash.is_none()
    }

    /// The parameters it gives a value of its own, all of each.
    pub(super) fn parameters(&self) -> Parameters {
        let sets = [
            (self.fill.is_some(), Parameter::Fill),
            (self.stroke.is_some(), Parameter::Stroke),
            (self.blend.is_some(), Parameter::Blend),
        ];
        let sets = sets.into_iter().filter(|(sets, _)| *sets);
        sets.fold(Parameters::default(), |all, (_, parameter)| {
            all | Parameters::of(&[parameter])
        })
    }

    /// Every parameter it changes, in whole or in part.
    pub(super) fn sets(&self) -> Parameters {
        let line = match self.dash {
            Some(_) => Parameters::of(&[Parameter::Line]),
            None => Parameters::default(),
        };
        self.parameters() | line
    }

    /// Whether every number asked for is one its operator admits.
    pub(super) fn is_writable(&self) -> bool {
        let finite = |values: &[f64]| values.iter().all(|value| value.is_finite());
        let color = |color: &Option<ObjectColor>| match color {
            None => true,
            Some(ObjectColor::Gray(gray)) => gray.is_finite(),
            Some(ObjectColor::Rgb(rgb)) => finite(rgb),
            Some(ObjectColor::Cmyk(cmyk)) => finite(cmyk),
            Some(ObjectColor::In { components, .. }) => finite(components),
        };
        // 8.4.3.6: a dash's elements "shall be nonnegative and not all zero".
        let dash = |(dashes, phase): &(Vec<f64>, f64)| {
            finite(dashes)
                && phase.is_finite()
                && *phase >= 0.0
                && dashes.iter().all(|dash| *dash >= 0.0)
                && (dashes.is_empty() || dashes.iter().any(|dash| *dash > 0.0))
        };
        color(&self.fill)
            && color(&self.stroke)
            && self.dash.as_ref().is_none_or(dash)
            && self.matrix.is_none_or(|matrix| matrix.is_finite())
    }

    /// The operators that make the change, but for its matrix.
    pub(super) fn operators(&self, editor: &DocumentEditor, scope: &mut Scope) -> Vec<u8> {
        let mut out = Vec::new();
        if let Some(color) = &self.fill {
            write_color(&mut out, color, false);
        }
        if let Some(color) = &self.stroke {
            write_color(&mut out, color, true);
        }
        if let Some(mode) = self.blend {
            write_blend(&mut out, mode, editor, scope);
        }
        if let Some((dashes, phase)) = &self.dash {
            write_dash(&mut out, dashes, *phase);
        }
        out
    }
}

/// Refuses a change that names a colour space or a pattern the stream's resources
/// do not hold, or gives a space another number of components than it has.
pub(super) fn holds(
    rewrite: &Rewrite<'_>,
    index: usize,
    change: &Change,
    editor: &DocumentEditor,
    scope: &Scope,
) -> Result<(), EditError> {
    for color in [&change.fill, &change.stroke].into_iter().flatten() {
        let ObjectColor::In {
            space,
            components,
            pattern,
        } = color
        else {
            continue;
        };
        let missing = |name: &[u8]| EditError::NoSuchResource {
            object: rewrite.id(index),
            name: name.to_vec(),
        };
        if !is_device_space(space) && scope.named(editor, b"ColorSpace", space).is_none() {
            return Err(missing(space));
        }
        if let Some(pattern) = pattern {
            if scope.named(editor, b"Pattern", pattern).is_none() {
                return Err(missing(pattern));
            }
            continue;
        }
        let names: &PageResources = &rewrite.stream.names;
        let wants = FontSource::color_components(names, space);
        if wants.is_some_and(|wants| wants != components.len()) {
            let object = rewrite.id(index);
            return Err(EditError::BadColor { object });
        }
    }
    Ok(())
}

/// A colour of a device space chosen by name as the operator that chooses it
/// writes one: what the two say is the same.
fn plain(color: &ObjectColor) -> ObjectColor {
    if let ObjectColor::In {
        space,
        components,
        pattern: None,
    } = color
    {
        match (space.as_slice(), components.as_slice()) {
            (b"DeviceGray" | b"G", [gray]) => return ObjectColor::Gray(*gray),
            (b"DeviceRGB" | b"RGB", [r, g, b]) => return ObjectColor::Rgb([*r, *g, *b]),
            (b"DeviceCMYK" | b"CMYK", [c, m, y, k]) => {
                return ObjectColor::Cmyk([*c, *m, *y, *k]);
            }
            _ => {}
        }
    }
    color.clone()
}

/// The operators of Table 74 that set `color`.
fn write_color(out: &mut Vec<u8>, color: &ObjectColor, stroke: bool) {
    let mut set = |values: &[f64], operators: [&[u8]; 2]| {
        let operands: Vec<Token> = values.iter().copied().map(Token::Number).collect();
        write_operation(out, &operands, operators[usize::from(stroke)]);
    };
    match color {
        ObjectColor::Gray(gray) => set(&[*gray], [b"g", b"G"]),
        ObjectColor::Rgb(rgb) => set(rgb, [b"rg", b"RG"]),
        ObjectColor::Cmyk(cmyk) => set(cmyk, [b"k", b"K"]),
        ObjectColor::In {
            space,
            components,
            pattern,
        } => {
            let [chooses, colours]: [&[u8]; 2] = if stroke {
                [b"CS", b"SCN"]
            } else {
                [b"cs", b"scn"]
            };
            write_operation(out, &[Token::Name(space.clone())], chooses);
            let mut operands: Vec<Token> = components.iter().copied().map(Token::Number).collect();
            operands.extend(pattern.clone().map(Token::Name));
            if !operands.is_empty() {
                write_operation(out, &operands, colours);
            }
        }
    }
}

/// `gs`, naming a graphics state that sets the blend mode and nothing else.
pub(super) fn write_blend(
    out: &mut Vec<u8>,
    mode: BlendMode,
    editor: &DocumentEditor,
    scope: &mut Scope,
) {
    let name = scope.blend(editor, mode);
    write_operation(out, &[Token::Name(name)], b"gs");
}

pub(super) fn write_dash(out: &mut Vec<u8>, dashes: &[f64], phase: f64) {
    let mut operands = vec![Token::ArrayOpen];
    operands.extend(dashes.iter().copied().map(Token::Number));
    operands.extend([Token::ArrayClose, Token::Number(phase)]);
    write_operation(out, &operands, b"d");
}

/// Draws the object at `index`, which is no text, as `change` has it, in the layer it is put in.
pub(super) fn change(
    rewrite: &mut Rewrite<'_>,
    index: usize,
    change: &Change,
    editor: &DocumentEditor,
    scope: &mut Scope,
) -> Result<(), EditError> {
    let read = rewrite.read;
    let Some(object) = read.objects.get(index) else {
        return Err(rewrite.no_such_object(index));
    };
    let sets = !change.sets_nothing();
    if sets {
        rewrite.saves(index)?;
    }
    let mut set = Vec::new();
    if let Some(matrix) = &change.matrix {
        // What is drawn next begins at the point this leaves, which would move
        // with it.
        if object.read_later {
            return Err(rewrite.entangled(index));
        }
        let carried = carrying(&object.state.matrix, matrix);
        let carried = carried.ok_or_else(|| rewrite.singular(index))?;
        write_matrix(&mut set, &carried, b"cm");
    }
    set.extend(change.operators(editor, scope));

    if let ObjectKind::Path(path) = &object.kind {
        return change_path(rewrite, index, path, change, &set);
    }
    // An inline image with no `EI` runs to the end of its stream, and would take
    // the `Q` in.
    let ends: &[u8] = match &object.kind {
        ObjectKind::InlineImage { ended: false, .. } => b"\nEI",
        _ => b"",
    };
    for span in object.spans() {
        let own = [&*rewrite.draws(index, &span), ends].concat();
        let own = if sets { apart(&set, &own) } else { own };
        let with = rewrite.layered(index, own);
        rewrite.replace(index, span, with)?;
    }
    Ok(())
}

/// `own` between `q` and `Q`, `set` run before it.
fn apart(set: &[u8], own: &[u8]) -> Vec<u8> {
    [b"\nq\n", set, own, b"\nQ"].concat()
}

/// A path, whose operators may be apart, and which may clip what follows it.
fn change_path(
    rewrite: &mut Rewrite<'_>,
    index: usize,
    path: &PathObject,
    change: &Change,
    set: &[u8],
) -> Result<(), EditError> {
    let operators = &path.operators;
    // 8.2 admits no other operator inside a path. One that only sets a
    // parameter does before the path what it does inside it; anything else
    // draws, or changes what the path is built or painted under, where it is.
    let only_sets = operators.between.iter().all(|between| between.sets_state);
    // A path that begins at a point an earlier one left does not move with it,
    // and is not built a second time at it.
    let sets = !change.sets_nothing();
    let leans = operators.leans && (change.matrix.is_some() || path.clip.is_some());
    if !only_sets || (sets && leans) {
        return Err(rewrite.entangled(index));
    }
    let spans = operators.spans();
    let start = spans
        .first()
        .map_or(operators.paint.start, |span| span.start);
    let whole = start..operators.paint.end;
    if !sets {
        // Its clip outlives a layer as it does what a layer sets.
        let with = rewrite.layered(index, rewrite.written(&whole).to_vec());
        return rewrite.replace(index, whole, with);
    }
    let construction: Vec<u8> = operators
        .construction
        .iter()
        .flat_map(|span| rewrite.written(span))
        .copied()
        .collect();
    let mut with: Vec<u8> = operators
        .between
        .iter()
        .flat_map(|between| rewrite.written(&between.span))
        .copied()
        .collect();
    let painted = [construction.as_slice(), rewrite.written(&operators.paint)].concat();
    with.extend(rewrite.layered(index, apart(set, &painted)));
    // 8.5.4: a path clips once it is painted, so its clip outlives the `Q`, and
    // is made after it by the path built again and not painted.
    if let Some(even_odd) = path.clip {
        with.extend_from_slice(&construction);
        with.extend_from_slice(if even_odd { b"\nW* n" } else { b"\nW n" });
    }
    rewrite.replace(index, whole, with)
}

/// The operand of a `cm` that takes `from` to `to` (8.4.4), its six numbers the
/// ones the interpreter composes `from` with to `to` exactly, where any do, and
/// the nearest otherwise; `None` where `from` cannot be undone, or either is no
/// place a thing can be drawn.
pub(super) fn carrying(from: &Matrix, to: &Matrix) -> Option<Matrix> {
    let determinant = |m: &Matrix| m.a * m.d - m.b * m.c;
    let draws = |m: &Matrix| m.is_finite() && determinant(m).is_normal();
    if !draws(from) || !draws(to) {
        return None;
    }
    let (a, b) = row(from, (0.0, 0.0), (to.a, to.b));
    let (c, d) = row(from, (0.0, 0.0), (to.c, to.d));
    let (e, f) = row(from, (from.e, from.f), (to.e, to.f));
    let carried = Matrix { a, b, c, d, e, f };
    (carried.is_finite() && draws(&carried.then(from))).then_some(carried)
}

/// How many of the numbers nearest a row's solution are tried for each of its
/// two, which is six units in the last place either side.
const TRIED: usize = 13;

/// The pair a row of a matrix product takes through `m`'s linear part and
/// `offset` to `wanted`, as [`Matrix::then`] computes it.
fn row(m: &Matrix, offset: (f64, f64), wanted: (f64, f64)) -> (f64, f64) {
    let taken = |x: f64, y: f64| (x * m.a + y * m.c + offset.0, x * m.b + y * m.d + offset.1);
    let determinant = m.a * m.d - m.b * m.c;
    let solved = |(p, q): (f64, f64)| {
        (
            (p * m.d - q * m.c) / determinant,
            (q * m.a - p * m.b) / determinant,
        )
    };
    let (mut x, mut y) = solved((wanted.0 - offset.0, wanted.1 - offset.1));
    // What the first answer misses by, solved for in its turn.
    for _ in 0..2 {
        let (p, q) = taken(x, y);
        let (dx, dy) = solved((wanted.0 - p, wanted.1 - q));
        if (x + dx).is_finite() && (y + dy).is_finite() {
            x += dx;
            y += dy;
        }
    }
    let miss = |x: f64, y: f64| {
        let (p, q) = taken(x, y);
        (p - wanted.0).abs().max((q - wanted.1).abs())
    };
    let mut best = (x, y);
    let mut least = miss(x, y);
    for near_x in neighbours(x).take(TRIED) {
        for near_y in neighbours(y).take(TRIED) {
            let missed = miss(near_x, near_y);
            if missed < least {
                least = missed;
                best = (near_x, near_y);
            }
        }
        if least == 0.0 {
            break;
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn matrix([a, b, c, d, e, f]: [f64; 6]) -> Matrix {
        Matrix { a, b, c, d, e, f }
    }

    /// A `cm` between two matrices is the one that composes with the first to
    /// the second to the bit, and a plain number where one does.
    #[test]
    fn a_matrix_is_carried_to_the_one_asked_for() {
        let from = matrix([60.0, 0.0, 0.0, 40.0, 100.0, 60.0]);
        let to = matrix([90.0, 0.0, 0.0, 60.0, 121.0, 70.0]);
        let carried = carrying(&from, &to).expect("it can be");
        assert_eq!(carried, matrix([1.5, 0.0, 0.0, 1.5, 0.35, 0.25]));
        assert_eq!(carried.then(&from), to);
        let carried = carrying(&Matrix::IDENTITY, &to);
        assert_eq!(carried, Some(to), "from the page's own space, itself");
    }

    /// A matrix that cannot be undone, and one nothing can be drawn under, have
    /// none between them and any other.
    #[test]
    fn a_singular_matrix_is_carried_nowhere() {
        let flat = matrix([1.0, 2.0, 2.0, 4.0, 5.0, 5.0]);
        let endless = Matrix::scale(f64::INFINITY, 1.0);
        for other in [flat, endless, Matrix::scale(0.0, 0.0)] {
            assert_eq!(carrying(&other, &Matrix::IDENTITY), None);
            assert_eq!(carrying(&Matrix::IDENTITY, &other), None);
        }
    }

    /// The number of a `cm` from the one to the other that lands furthest from the one
    /// asked for, where that is further than a few units in the last place of what is
    /// composed: of the products each number is the sum of, which are far larger than
    /// it where `from` is nearly flat.
    fn misses(from: &Matrix, to: &Matrix) -> Option<String> {
        let carried = carrying(from, to).expect("neither is singular");
        let landed = carried.then(from);
        let composed = |(x, y): (f64, f64), (m, n): (f64, f64), offset: f64| {
            (x * m).abs() + (y * n).abs() + offset.abs()
        };
        let (across, up) = ((from.a, from.c), (from.b, from.d));
        let first = (carried.a, carried.b);
        let second = (carried.c, carried.d);
        let last = (carried.e, carried.f);
        let numbers = [
            (landed.a, to.a, composed(first, across, 0.0)),
            (landed.b, to.b, composed(first, up, 0.0)),
            (landed.c, to.c, composed(second, across, 0.0)),
            (landed.d, to.d, composed(second, up, 0.0)),
            (landed.e, to.e, composed(last, across, from.e)),
            (landed.f, to.f, composed(last, up, from.f)),
        ];
        let misses = numbers.into_iter().filter_map(|(is, was, of)| {
            let times = (is - was).abs() / (f64::EPSILON * (of + was.abs()));
            (times > 4.0).then(|| (times, format!("{is} for {was}, {times} units off")))
        });
        let furthest = misses.max_by(|(a, _), (b, _)| a.total_cmp(b));
        furthest.map(|(_, miss)| miss)
    }

    /// Where a matrix is nearly flat a `cm` to another has large numbers, whose
    /// products nearly cancel, and it lands as near as their last places let it.
    #[test]
    fn a_nearly_flat_matrix_is_carried_as_near_as_it_can_be() {
        let flat = [
            769.0584893583405,
            -459.07099232706037,
            656.9153889727006,
            -392.1315744433449,
            0.0,
            0.0,
        ];
        let to = [0.0, 415.3133396130673, -833.4244453766901, 0.0, 0.0, 0.0];
        assert_eq!(misses(&matrix(flat), &matrix(to)), None);
    }

    proptest! {
        /// Between any two matrices a page is drawn under, the carried one lands
        /// where it is asked to.
        #[test]
        fn a_carried_matrix_lands(
            from in proptest::array::uniform6(-900.0f64..900.0),
            to in proptest::array::uniform6(-900.0f64..900.0),
        ) {
            let (from, to) = (matrix(from), matrix(to));
            let det = |m: &Matrix| (m.a * m.d - m.b * m.c).abs();
            prop_assume!(det(&from) > 1.0 && det(&to) > 1.0);
            prop_assert_eq!(misses(&from, &to), None);
        }
    }
}
