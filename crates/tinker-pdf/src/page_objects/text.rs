//! A run's matrix, colours, blend mode and dash, what it shows and in what font,
//! inside a text object where 8.2 admits no `q`: what changes is set before the
//! run and put back after it by the operators that set it, or the run is set
//! apart, drawn in a text object of its own between a `q` and its `Q`.

use tinker_pdf_content::objects::{ColourSetBy, DrawnState, Show, TextRun};
use tinker_pdf_content::{
    state_after, write_operation, FontSource, GraphicsState, Matrix, TextRenderMode, Token,
};
use tinker_pdf_cos::Object;

use super::codes::Lacks;
use super::remove::{displacement, spacings, write_displacement};
use super::state::{carrying, write_blend, write_dash, Change};
use super::write::{write_matrix, ReadScope, Rewrite, Scope};
use super::{EditError, ObjectId, ObjectKind, PageObject, ShownGlyph};
use crate::{fonts, vector, DocumentEditor};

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

/// What an edit list asks a run to show, and in what.
#[derive(Clone, Debug, Default)]
pub(super) struct Words {
    pub(super) text: Option<String>,
    /// A font by its resource name, and a size, the run's own where `None`.
    pub(super) font: Option<(Vec<u8>, Option<f64>)>,
}

impl Words {
    pub(super) fn is_empty(&self) -> bool {
        self.text.is_none() && self.font.is_none()
    }

    /// Whether the size asked for is one `Tf` admits.
    pub(super) fn is_writable(&self) -> bool {
        let size = self.font.as_ref().and_then(|(_, size)| *size);
        size.is_none_or(f64::is_finite)
    }

    /// Leaves out what the run already is, which is then no change.
    pub(super) fn settle(&mut self, run: &super::TextRun) {
        self.text = self.text.take().filter(|text| *text != run.text);
        self.font = self.font.take().filter(|(name, size)| {
            Some(name) != run.font.name.as_ref() || size.is_some_and(|size| size != run.size)
        });
    }
}

/// A run being edited.
pub(super) struct Run<'r> {
    pub(super) index: usize,
    pub(super) run: &'r TextRun,
    /// The same as the page was read.
    pub(super) object: &'r PageObject,
    /// The resources it was read with.
    pub(super) resources: &'r ReadScope<'r>,
}

/// What a run is to show, where it is not its own operator.
pub(super) struct Shown {
    /// The state it is shown in: its own, but for the font.
    state: GraphicsState,
    /// `Tf`, where the font or the size is another, and what shows its glyphs
    /// from where the first of them stands.
    operators: Vec<u8>,
}

/// Draws a run as `change` has it, showing what `words` has it show.
pub(super) fn change(
    rewrite: &mut Rewrite<'_>,
    edited: &Run<'_>,
    change: &Change,
    words: &Words,
    editor: &DocumentEditor,
    scope: &mut Scope,
) -> Result<(), EditError> {
    let read = rewrite.read;
    let &Run { index, run, .. } = edited;
    let Some(state) = read.objects.get(index).map(|object| &object.state) else {
        return Err(rewrite.no_such_object(index));
    };
    let shown = match words.is_empty() {
        true => None,
        false => Some(reworded(rewrite, edited, state, words, editor, scope)?),
    };
    let shown = shown.as_ref();
    let joined = joined(rewrite, index, run);
    // Set apart, a run is drawn as it would be on its own under the matrix
    // asked for, to the bit; so a matrix sets a run apart wherever it can be.
    let apart = joined.is_none();
    if apart && change.matrix.is_some() {
        return set_apart(rewrite, edited, state, change, shown, editor, scope);
    }
    let Some(back) = set_back(rewrite, state, change, words, editor, scope) else {
        if apart {
            return set_apart(rewrite, edited, state, change, shown, editor, scope);
        }
        return Err(refusal(rewrite.id(index), joined));
    };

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
        let placed = carrying(ctm, &begins(run, shown).then(matrix));
        let placed = placed.ok_or_else(|| rewrite.singular(index))?;
        spacings(&mut with, run);
        with.extend(shown_from(rewrite.written(&run.span), run, shown, &placed));
        rewrite.put_back(index, rewrite.reads_from(run.span.end), &run.after)?;
    } else if let Some(shown) = shown {
        show_in_place(rewrite, edited, shown, &mut with)?;
    } else {
        with.extend_from_slice(rewrite.written(&run.span));
    }
    if !back.is_empty() {
        with.push(b'\n');
        with.extend(back);
    }
    rewrite.replace(index, run.span.clone(), with)
}

/// Draws a run in a text object of its own, between a `q` and its `Q`, and has
/// the rest of its text object go on in another.
fn set_apart(
    rewrite: &mut Rewrite<'_>,
    edited: &Run<'_>,
    state: &DrawnState,
    change: &Change,
    shown: Option<&Shown>,
    editor: &DocumentEditor,
    scope: &mut Scope,
) -> Result<(), EditError> {
    let &Run { index, run, .. } = edited;
    rewrite.saves(index)?;
    let mut with = vec![b'\n'];
    spacings(&mut with, run);
    with.extend_from_slice(b"ET\nq\n");
    if let Some(matrix) = &change.matrix {
        let carried = carrying(&state.matrix, matrix);
        let carried = carried.ok_or_else(|| rewrite.singular(index))?;
        write_matrix(&mut with, &carried, b"cm");
    }
    with.extend(change.operators(editor, scope));
    with.extend_from_slice(b"BT\n");
    let own = rewrite.written(&run.span);
    with.extend(shown_from(own, run, shown, &begins(run, shown)));
    with.extend_from_slice(b"\nET\nQ\nBT");
    rewrite.replace(index, run.span.clone(), with)?;
    rewrite.put_back(index, rewrite.reads_from(run.span.end), &run.after)
}

/// Shows what a run is to show where the run stands, `with` going before it, and
/// leaves the pen where the run left it for what shows next from it.
fn show_in_place(
    rewrite: &mut Rewrite<'_>,
    edited: &Run<'_>,
    shown: &Shown,
    with: &mut Vec<u8>,
) -> Result<(), EditError> {
    let &Run { index, run, .. } = edited;
    spacings(with, run);
    if matches!(run.show, Show::Quote | Show::DoubleQuote) {
        write_operation(with, &[], b"T*");
    }
    // What moves the first glyph along is of the size the run had.
    let (lead, _) = run.shown();
    let number = |t: &&Token| matches!(t, Token::Number(number) if number.is_finite());
    let lead: Vec<Token> = lead.iter().filter(number).cloned().collect();
    if !lead.is_empty() {
        write_displacement(with, &lead);
    }
    with.extend_from_slice(&shown.operators);
    let reads = rewrite.reads_from(run.span.end);
    if reads.pen.is_none() {
        return Ok(());
    }
    let fonts = edited.resources.get();
    let from = (run.placed, run.after.line);
    let (_, (pen, _)) = state_after(&shown.operators, &shown.state, from, fonts);
    if pen == run.after.text {
        return Ok(());
    }
    // Moved on, or back, by the number that does it; or put back there, where
    // none does.
    let text = &shown.state.text;
    let font = text.font.as_deref().unwrap_or_default();
    let vertical = FontSource::is_vertical(fonts, font);
    match displacement(text, &pen, &run.after.text, vertical) {
        Some(numbers) => {
            let numbers: Vec<Token> = numbers.into_iter().map(Token::Number).collect();
            with.push(b'\n');
            write_displacement(with, &numbers);
            with.pop();
            Ok(())
        }
        None => rewrite.put_back(index, reads, &run.after),
    }
}

/// What a run is to show under `words`: its text in the codes of its font, or
/// of the font asked for; or its own strings, where only their size is another.
pub(super) fn reworded(
    rewrite: &Rewrite<'_>,
    edited: &Run<'_>,
    state: &DrawnState,
    words: &Words,
    editor: &DocumentEditor,
    scope: &Scope,
) -> Result<Shown, EditError> {
    let &Run { index, run, .. } = edited;
    let object = || rewrite.id(index);
    let ObjectKind::Text(own) = &edited.object.kind else {
        return Err(EditError::NotText { object: object() });
    };
    let drawn = rewrite.read.objects.get(index);
    // A path drawn later begins at the point a procedure of it left.
    if drawn.is_some_and(|drawn| drawn.read_later) {
        return Err(rewrite.entangled(index));
    }
    let resources = edited.resources;
    let mut state = state.graphics.clone();
    let mut operators = Vec::new();
    let mut another = false;
    if let Some((name, size)) = &words.font {
        let known = resources.get().named_font(name).is_some();
        if !known || scope.named(editor, b"Font", name).is_none() {
            return Err(EditError::NoSuchResource {
                object: object(),
                name: name.clone(),
            });
        }
        let text = &mut state.text;
        another = text.font.as_ref() != Some(name);
        text.font = Some(name.clone());
        text.size = size.unwrap_or(text.size);
        let operands = [Token::Name(name.clone()), Token::Number(text.size)];
        write_operation(&mut operators, &operands, b"Tf");
    }
    // In another font a run says what it said, which it has to have said.
    let silent = own.glyphs.iter().any(|glyph| glyph.text.is_empty());
    let text = match &words.text {
        Some(text) => Some(text),
        // What it shows is known only as far as the interpreter read it.
        None if !run.complete => return Err(EditError::PartlyRead { object: object() }),
        None if another && silent => return Err(EditError::NoText { object: object() }),
        None => another.then_some(&own.text),
    };
    match text {
        Some(text) => {
            let name = state.text.font.as_deref().unwrap_or_default();
            // Its own glyphs say which code it shows a character by.
            let shown: &[ShownGlyph] = if another { &[] } else { &own.glyphs };
            let seen = state.text.render_mode != TextRenderMode::Invisible;
            let codes = resources.encoded(text, shown, seen, name);
            let codes = codes.map_err(|lacks| {
                let object = object();
                let font = FontSource::font_name(resources.get(), name).map_or_else(
                    || String::from_utf8_lossy(&fonts::shown(name)).into_owned(),
                    |base| base.to_string(),
                );
                match lacks {
                    Lacks::Code(character) => EditError::NoCode {
                        object,
                        character,
                        font,
                    },
                    Lacks::Glyph(character) => EditError::NoGlyph {
                        object,
                        character,
                        font,
                    },
                }
            })?;
            write_operation(&mut operators, &[Token::String(codes)], b"Tj");
        }
        None => {
            let (_, shown) = run.shown();
            match shown {
                [string] => write_operation(&mut operators, std::slice::from_ref(string), b"Tj"),
                shown => {
                    let array = [&[Token::ArrayOpen], shown, &[Token::ArrayClose]].concat();
                    write_operation(&mut operators, &array, b"TJ");
                }
            }
        }
    }
    operators.pop();
    Ok(Shown { state, operators })
}

/// The operators that put back what `change` and `words` change of the state a
/// run is drawn in, as the stream set it; `None` where one cannot be put back in
/// place.
fn set_back(
    rewrite: &Rewrite<'_>,
    state: &DrawnState,
    change: &Change,
    words: &Words,
    editor: &DocumentEditor,
    scope: &mut Scope,
) -> Option<Vec<u8>> {
    let mut out = colors_set(rewrite, state, change, editor, scope)?;
    if words.font.is_some() {
        out.extend(font_set(rewrite, state, editor, scope)?);
    }
    if change.blend.is_some() {
        let mode = vector::blend(state.graphics.blend);
        write_blend(&mut out, mode, editor, scope);
    }
    if change.dash.is_some() {
        let graphics = &state.graphics;
        write_dash(&mut out, &graphics.dashes, graphics.dash_phase);
    }
    Some(out)
}

/// The operators that select the run's own font again, as the stream selected
/// it; `None` where nothing did.
fn font_set(
    rewrite: &Rewrite<'_>,
    state: &DrawnState,
    editor: &DocumentEditor,
    scope: &mut Scope,
) -> Option<Vec<u8>> {
    let by = rewrite.read.operators.get(state.set_by.font?)?;
    if by.operator == b"Tf" {
        let mut out = rewrite.whole(by)?.to_vec();
        out.push(b'\n');
        return Some(out);
    }
    // 8.4.5: a graphics state selects a font by reference, for which `Tf` needs
    // a name.
    let text = &state.graphics.text;
    let name = text.font.as_deref()?;
    let name = match fonts::reserved_reference(name) {
        Some(font) => scope.font(editor, Object::Ref(font)),
        None => name.to_vec(),
    };
    let mut out = Vec::new();
    let operands = [Token::Name(name), Token::Number(text.size)];
    write_operation(&mut out, &operands, b"Tf");
    Some(out)
}

/// The text matrix a run is shown from: where its first glyph stands, for what
/// is `shown` in its place; and for its own operator after the line feed of a
/// `'` or a `"`, and before the numbers a `TJ` begins with, which stay its own.
pub(super) fn begins(run: &TextRun, shown: Option<&Shown>) -> Matrix {
    match run.show {
        _ if shown.is_some() => run.placed,
        Show::Tj | Show::TJ => run.before.text,
        Show::Quote | Show::DoubleQuote => run.after.line,
    }
}

/// `Tm` to `place`, and what is `shown` in the run's place, or its own operator,
/// `written`, which then shows and no more: a `'`'s line feed and a `"`'s
/// spacings are the caller's.
pub(super) fn shown_from(
    written: &[u8],
    run: &TextRun,
    shown: Option<&Shown>,
    place: &Matrix,
) -> Vec<u8> {
    let mut out = Vec::new();
    write_matrix(&mut out, place, b"Tm");
    match (shown, run.show) {
        (Some(shown), _) => out.extend_from_slice(&shown.operators),
        (None, Show::Tj | Show::TJ) => out.extend_from_slice(written),
        (None, Show::Quote | Show::DoubleQuote) => {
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
