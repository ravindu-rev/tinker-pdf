//! A run's matrix, colours, blend mode and dash, inside a text object where 8.2
//! admits no `q`: what changes is set before the run and put back after it by
//! the operators that set it, or the run is set apart, drawn in a text object
//! of its own between a `q` and its `Q`.

use tinker_pdf_content::objects::{ColourSetBy, DrawnState, Show, TextRun};
use tinker_pdf_content::{write_operation, Matrix, Token};

use super::remove::spacings;
use super::state::{carrying, write_blend, write_dash, Change};
use super::write::{write_matrix, Rewrite, Scope};
use super::{EditError, ObjectId};
use crate::{vector, DocumentEditor};

/// Why a run cannot be set apart from the text object it stands in.
#[derive(Clone, Copy, Debug)]
enum Joined {
    /// It stands in none that was kept, or in a stream cut short.
    Nowhere,
    /// The object's outlines clip together at its `ET` (9.3.6).
    Clips,
    /// A marked-content sequence opened inside the text object is open there,
    /// and 14.6.1 has neither end while the other is open.
    Sequence,
}

/// Draws the run at `index` as `change` has it.
pub(super) fn change(
    rewrite: &mut Rewrite<'_>,
    index: usize,
    run: &TextRun,
    change: &Change,
    editor: &DocumentEditor,
    scope: &mut Scope,
) -> Result<(), EditError> {
    let read = rewrite.read;
    let Some(state) = read.objects.get(index).map(|object| &object.state) else {
        return Err(rewrite.no_such_object(index));
    };
    let joined = joined(rewrite, index, run);
    let colors = colors_set(rewrite, state, change, editor, scope);

    // Set apart, a run is drawn as it would be on its own under the matrix
    // asked for, to the bit; so a matrix sets a run apart wherever it can be.
    if joined.is_none() && (change.matrix.is_some() || colors.is_none()) {
        rewrite.saves(index)?;
        let mut set = Vec::new();
        if let Some(matrix) = &change.matrix {
            let carried = carrying(&state.matrix, matrix);
            let carried = carried.ok_or_else(|| rewrite.singular(index))?;
            write_matrix(&mut set, &carried, b"cm");
        }
        set.extend(change.operators(editor, scope));
        let mut with = vec![b'\n'];
        spacings(&mut with, run);
        with.extend_from_slice(b"ET\nq\n");
        with.extend(set);
        with.extend_from_slice(b"BT");
        with.extend(shown_from(rewrite, run, &begins(run)));
        with.extend_from_slice(b"\nET\nQ\nBT");
        let reads = rewrite.reads_after(run);
        rewrite.replace(index, run.span.clone(), with);
        return rewrite.put_back(index, reads, &run.after);
    }

    let Some(mut put_back) = colors else {
        return Err(refusal(rewrite.id(index), joined));
    };
    if change.blend.is_some() {
        let mode = vector::blend(state.graphics.blend);
        write_blend(&mut put_back, mode, editor, scope);
    }
    if change.dash.is_some() {
        let graphics = &state.graphics;
        write_dash(&mut put_back, &graphics.dashes, graphics.dash_phase);
    }
    let mut with = vec![b'\n'];
    with.extend(change.operators(editor, scope));
    if let Some(matrix) = &change.matrix {
        // Placed by its text matrix instead, which carries its glyphs as the
        // CTM would and leaves the width and the dash of a stroke as they are:
        // so a run that is stroked may only be carried without being scaled.
        let ctm = &state.matrix;
        let same_scale = (ctm.a, ctm.b, ctm.c, ctm.d) == (matrix.a, matrix.b, matrix.c, matrix.d);
        if state.graphics.text.render_mode.strokes() && !same_scale {
            return Err(refusal(rewrite.id(index), joined));
        }
        let placed = carrying(ctm, &begins(run).then(matrix));
        let placed = placed.ok_or_else(|| rewrite.singular(index))?;
        spacings(&mut with, run);
        with.extend(shown_from(rewrite, run, &placed));
        let reads = rewrite.reads_after(run);
        rewrite.put_back(index, reads, &run.after)?;
    } else {
        with.extend_from_slice(rewrite.written(&run.span));
    }
    if !put_back.is_empty() {
        with.push(b'\n');
        with.extend(put_back);
    }
    rewrite.replace(index, run.span.clone(), with);
    Ok(())
}

/// The text matrix the run's operator shows from: after the line feed of a `'`
/// or a `"`, and before the numbers a `TJ` begins with, which stay its own.
fn begins(run: &TextRun) -> Matrix {
    match run.show {
        Show::Tj | Show::TJ => run.before.text,
        Show::Quote | Show::DoubleQuote => run.after.line,
    }
}

/// `Tm` to `place`, and the run's operator, which shows and no more: a `'`'s
/// line feed and a `"`'s spacings are the caller's.
fn shown_from(rewrite: &Rewrite<'_>, run: &TextRun, place: &Matrix) -> Vec<u8> {
    let mut out = vec![b'\n'];
    write_matrix(&mut out, place, b"Tm");
    match run.show {
        Show::Tj | Show::TJ => out.extend_from_slice(rewrite.written(&run.span)),
        Show::Quote | Show::DoubleQuote => {
            let string = run.operands.last().map(std::slice::from_ref);
            write_operation(&mut out, string.unwrap_or_default(), b"Tj");
            out.pop();
        }
    }
    out
}

fn refusal(object: ObjectId, joined: Option<Joined>) -> EditError {
    match joined {
        Some(Joined::Clips) => EditError::ClippingText { object },
        Some(Joined::Sequence) => EditError::SplitsSequence { object },
        Some(Joined::Nowhere) | None => EditError::Entangled { object },
    }
}

/// What keeps the run at `index` in its text object, where anything does.
fn joined(rewrite: &Rewrite<'_>, index: usize, run: &TextRun) -> Option<Joined> {
    let read = rewrite.read;
    let Some(text) = run.inside.and_then(|inside| read.texts.get(inside)) else {
        return Some(Joined::Nowhere);
    };
    if text.cut {
        return Some(Joined::Nowhere);
    }
    if text.clips {
        return Some(Joined::Clips);
    }
    let innermost = read.objects.get(index).and_then(|object| object.scope);
    let sequence = innermost.and_then(|scope| read.scopes.get(scope));
    // The sequences around it opened earlier still, so the innermost says.
    sequence
        .is_some_and(|sequence| sequence.begin.start >= text.begin.end)
        .then_some(Joined::Sequence)
}

/// The operators that put back the colours `change` changes, as the stream set
/// them; `None` where one cannot be put back in place.
fn colors_set(
    rewrite: &Rewrite<'_>,
    state: &DrawnState,
    change: &Change,
    editor: &DocumentEditor,
    scope: &Scope,
) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    if change.fill.is_some() {
        out.extend(color_set(rewrite, state.set_by.fill, b"g", editor, scope)?);
    }
    if change.stroke.is_some() {
        out.extend(color_set(
            rewrite,
            state.set_by.stroke,
            b"G",
            editor,
            scope,
        )?);
    }
    Some(out)
}

/// The operators that set a colour, as the stream wrote them, `gray` choosing
/// DeviceGray for it.
///
/// None do where a page has the colour 8.4.1 begins with and its resources take
/// DeviceGray for another space (8.6.5.6), which no operator then chooses; nor
/// where the interpreter read less of an operator than it writes.
fn color_set(
    rewrite: &Rewrite<'_>,
    by: ColourSetBy,
    gray: &[u8],
    editor: &DocumentEditor,
    scope: &Scope,
) -> Option<Vec<u8>> {
    let operators = &rewrite.read.operators;
    let mut out = Vec::new();
    match by.space {
        Some(space) => out.extend_from_slice(rewrite.whole(operators.get(space)?)?),
        None if scope.named(editor, b"ColorSpace", b"DefaultGray").is_some() => return None,
        None => write_operation(&mut out, &[Token::Number(0.0)], gray),
    }
    if let Some(colour) = by.colour {
        out.push(b'\n');
        out.extend_from_slice(rewrite.whole(operators.get(colour)?)?);
    }
    out.push(b'\n');
    Some(out)
}
