//! Removing an object: its own operators go, or as little of them as leaves
//! what follows drawn as it was.

use tinker_pdf_content::objects::{ObjectKind, Show, TextRun};
use tinker_pdf_content::{write_operation, Matrix, TextState, Token};

use super::rewrite::Rewrite;
use super::EditError;

/// Takes the object at `index` out of its stream.
pub(super) fn remove(rewrite: &mut Rewrite<'_>, index: usize) -> Result<(), EditError> {
    let read = rewrite.read;
    let Some(object) = read.objects.get(index) else {
        return Err(rewrite.no_such_object(index));
    };
    match &object.kind {
        // 8.5.3.1: `n` ends a path and paints nothing, so a clip the path makes
        // is still made, and a point the next path begins at still set.
        ObjectKind::Path(path) if path.clip.is_some() || object.read_later => {
            rewrite.replace(index, path.operators.paint.clone(), b"\nn".to_vec())?;
        }
        // What a form or a glyph's procedure leaves behind it — the point a path
        // begins at, a `W` nothing has taken — goes with the operator that ran
        // it, and what follows is not then drawn as it was.
        _ if object.read_later => return Err(rewrite.entangled(index)),
        ObjectKind::Form(form) if form.leaves_clip => return Err(rewrite.entangled(index)),
        ObjectKind::Text(run) => {
            // 9.3.6: its outlines are part of a clip, which with them gone would
            // let less through, or everything where they are all there is.
            let text = &object.state.graphics.text;
            let facts = rewrite.facts();
            let clips = |inside| read.cut || facts.clipping.contains(&inside);
            if text.render_mode.clips() && run.inside.is_none_or(clips) {
                let object = rewrite.id(index);
                return Err(EditError::ClippingText { object });
            }
            remove_run(rewrite, index, run, text)?;
        }
        _ => {
            for span in object.spans() {
                rewrite.replace(index, span, Vec::new())?;
            }
        }
    }
    Ok(())
}

/// Takes a run out, leaving the pen where the run would have for what shows
/// next from it.
fn remove_run(
    rewrite: &mut Rewrite<'_>,
    index: usize,
    run: &TextRun,
    text: &TextState,
) -> Result<(), EditError> {
    let reads = rewrite.reads_from(run.span.end);
    let mut with = Vec::new();
    let mut from = run.before.text;
    if matches!(run.show, Show::Quote | Show::DoubleQuote) {
        // 9.4.3: `'` is `T*` and `"` sets two parameters first, which outlast
        // the text object.
        spacings(&mut with, run);
        if reads.pen.is_some() || reads.line.is_some() {
            write_operation(&mut with, &[], b"T*");
        }
        from = run.after.line;
    }
    let to = run.after.text;
    if reads.pen.is_some() && from != to {
        match displacement(text, &from, &to, run.vertical) {
            Some(numbers) => {
                let numbers: Vec<Token> = numbers.into_iter().map(Token::Number).collect();
                write_displacement(&mut with, &numbers);
            }
            None => rewrite.put_back(index, reads, &run.after)?,
        }
    }
    if !with.is_empty() {
        with.insert(0, b'\n');
    }
    rewrite.replace(index, run.span.clone(), with)
}

/// The `Tw` and `Tc` a `"` sets, as operators of their own.
pub(super) fn spacings(out: &mut Vec<u8>, run: &TextRun) {
    if run.show != Show::DoubleQuote {
        return;
    }
    if let [.., word @ Token::Number(_), character @ Token::Number(_), _] = run.operands.as_slice()
    {
        write_operation(out, std::slice::from_ref(word), b"Tw");
        write_operation(out, std::slice::from_ref(character), b"Tc");
    }
}

/// `[numbers] TJ`: a displacement and nothing shown (9.4.3).
pub(super) fn write_displacement(out: &mut Vec<u8>, numbers: &[Token]) {
    let mut operands = vec![Token::ArrayOpen];
    operands.extend_from_slice(numbers);
    operands.push(Token::ArrayClose);
    write_operation(out, &operands, b"TJ");
}

/// How far either side of a number its neighbours are tried.
const NEIGHBOURS: i64 = 48;

/// The numbers of a `TJ` array that take the pen from `from` to `to`, as the
/// interpreter moves it, to the bit: one where one does, or two, the second a
/// correction of the first's rounding. `None` where the two stand apart by more
/// than a displacement along the baseline, or where none lands exactly.
pub(super) fn displacement(
    text: &TextState,
    from: &Matrix,
    to: &Matrix,
    vertical: bool,
) -> Option<Vec<f64>> {
    let lands = |numbers: &[f64]| {
        let at = numbers
            .iter()
            .fold(*from, |at, number| text.adjusted(&at, *number, vertical));
        at == *to
    };
    let nearest = number_to(text, from, to, vertical)?;
    let rounded = (nearest * 1000.0).round() / 1000.0;
    for first in [rounded, nearest] {
        if lands(&[first]) {
            return Some(vec![first]);
        }
    }
    let one = neighbours(nearest).find(|first| lands(&[*first]));
    if let Some(first) = one {
        return Some(vec![first]);
    }
    [rounded, nearest].into_iter().find_map(|first| {
        let near = text.adjusted(from, first, vertical);
        neighbours(number_to(text, &near, to, vertical)?)
            .find(|second| lands(&[first, *second]))
            .map(|second| vec![first, second])
    })
}

/// The number of a `TJ` array whose displacement goes from `from` nearest `to`;
/// `None` in a font of no size, or along no baseline.
fn number_to(text: &TextState, from: &Matrix, to: &Matrix, vertical: bool) -> Option<f64> {
    let (across, up) = if vertical {
        (from.c, from.d)
    } else {
        (from.a, from.b)
    };
    let along = if across.abs() >= up.abs() {
        (to.e - from.e) / across
    } else {
        (to.f - from.f) / up
    };
    let em = if vertical {
        text.size
    } else {
        text.size * text.horizontal_scale
    };
    let number = -along * 1000.0 / em;
    number.is_finite().then_some(number)
}

/// The numbers of a `TJ` array that take the pen from `from` to `to`, both on
/// one baseline: there to the bit where any do ([`displacement`]), and as near as
/// one comes where, along a baseline that is turned, none does.
pub(super) fn numbers_to(text: &TextState, from: &Matrix, to: &Matrix, vertical: bool) -> Vec<f64> {
    if from == to {
        return Vec::new();
    }
    let exact = displacement(text, from, to, vertical);
    exact.unwrap_or_else(|| number_to(text, from, to, vertical).into_iter().collect())
}

/// `value` and the numbers next to it, nearest first.
pub(super) fn neighbours(value: f64) -> impl Iterator<Item = f64> {
    let bits = value.to_bits() as i64;
    (0..=2 * NEIGHBOURS).filter_map(move |turn| {
        let step = (turn + 1) / 2 * if turn % 2 == 0 { 1 } else { -1 };
        let near = f64::from_bits(bits.checked_add(step)? as u64);
        (near.is_finite() && near.is_sign_negative() == value.is_sign_negative()).then_some(near)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn text(size: f64, horizontal_scale: f64) -> TextState {
        TextState {
            size,
            horizontal_scale,
            ..TextState::default()
        }
    }

    /// Where the pen goes for `numbers`.
    fn moved(text: &TextState, from: &Matrix, numbers: &[f64], vertical: bool) -> Matrix {
        numbers
            .iter()
            .fold(*from, |at, number| text.adjusted(&at, *number, vertical))
    }

    /// A displacement of a round number is that number, and one of no distance
    /// is none.
    #[test]
    fn a_displacement_is_the_number_that_makes_it() {
        let state = text(12.0, 1.0);
        let from = Matrix::translate(30.0, 200.0);
        for number in [-834.0, 250.0, -0.5, 1000.0] {
            let to = moved(&state, &from, &[number], false);
            assert_eq!(displacement(&state, &from, &to, false), Some(vec![number]));
        }
        assert_eq!(displacement(&state, &from, &from, false), Some(vec![0.0]));
        // Off the baseline, turned, or in a font of no size: none is one.
        let up = Matrix::translate(30.0, 201.0);
        assert_eq!(displacement(&state, &from, &up, false), None);
        let turned = Matrix { b: 1.0, ..from };
        assert_eq!(displacement(&state, &from, &turned, false), None);
        let none = text(0.0, 1.0);
        assert_eq!(displacement(&none, &from, &up, false), None);
    }

    proptest! {
        /// Wherever a run along a level baseline left the pen, a displacement
        /// leaves it there to the bit, in one number or two.
        #[test]
        fn a_displacement_lands_to_the_bit(
            size in 0.1f64..400.0,
            scale in 0.2f64..3.0,
            x in -2000.0f64..2000.0,
            widths in proptest::collection::vec(0.0f64..1200.0, 1..30),
            spacing in -2.0f64..2.0,
        ) {
            let state = text(size, scale);
            let from = Matrix::translate(x, 71.3);
            let to = widths.iter().fold(from, |at, width| {
                let tx = (width / 1000.0 * size + spacing) * scale;
                Matrix::translate(tx, 0.0).then(&at)
            });
            let numbers = displacement(&state, &from, &to, false);
            prop_assert!(numbers.is_some());
            let numbers = numbers.unwrap_or_default();
            prop_assert!(numbers.len() <= 2);
            prop_assert_eq!(moved(&state, &from, &numbers, false), to);
        }
    }
}
