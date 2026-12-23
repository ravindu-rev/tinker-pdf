//! Glyphs taken out of a run and a text shown in their place, the run's other
//! glyphs staying as they are, where they are
//! (`docs/design/page-objects.md`, "Text found on a line").

use std::ops::Range;

use tinker_pdf_content::objects::DrawnState;
use tinker_pdf_content::{write_operation, Matrix, TextState, Token};
use tinker_pdf_cos::Object;
use tinker_pdf_shape::bidi::BaseDirection;

use super::parameters::{Parameter, Parameters};
use super::remove::numbers_to;
use super::rewrite::Rewrite;
use super::scope::Scope;
use super::setting::{along, Dress, Set, Setter, Showing};
use super::stretch::{written, Written};
use super::text::{lacking, language_of, put_back, Run, Shown};
use super::{EditError, ObjectKind};
use crate::DocumentEditor;

/// Glyphs of a run something else is to be shown in place of.
#[derive(Clone, Debug)]
pub(super) struct Cut {
    /// Which they are.
    pub(super) glyphs: Range<usize>,
    /// What is shown for them; `None` where another run shows it, or nothing
    /// does.
    pub(super) value: Option<Value>,
}

/// A text shown in the place of glyphs.
#[derive(Clone, Debug)]
pub(super) struct Value {
    /// It, on one line.
    pub(super) text: String,
    /// The direction of the paragraph it is a line of.
    pub(super) direction: BaseDirection,
    /// Where what it stands for begins and ends, in ems along the baseline from
    /// where the first of the glyphs is placed.
    pub(super) room: (f64, f64),
    /// How much of what it leaves of that is before it: none, half or all.
    pub(super) before: f64,
}

/// What a run shows with `cuts` made in it, in their order: its own strings up
/// to each, the text in the place of the glyphs cut, and its own strings on from
/// the glyph after them, which stands where it stood.
pub(super) fn cut(
    rewrite: &Rewrite<'_>,
    edited: &Run<'_>,
    state: &DrawnState,
    cuts: &[Cut],
    editor: &DocumentEditor,
    scope: &mut Scope,
) -> Result<Shown, EditError> {
    let &Run { index, run, .. } = edited;
    let resources = edited.resources;
    let partly = || EditError::PartlyRead {
        object: rewrite.id(index),
    };
    let ObjectKind::Text(own) = &edited.object.kind else {
        return Err(EditError::NotText {
            object: rewrite.id(index),
        });
    };
    let text = &state.graphics.text;
    let name = text.font.as_deref().unwrap_or_default();
    let (font, _) = resources.named_font(name).ok_or_else(partly)?;
    let written = written(run, text, &font).ok_or_else(partly)?;
    let (known, vertical) = (rewrite.known, run.vertical);
    let language = language_of(rewrite, index, editor);
    let own = &own.glyphs;
    let setter = Setter::of(resources, text, vertical, own, language, known);
    let mut setter = setter.ok_or_else(partly)?.editing(editor);
    let mut dress = Dress::default();
    let mut gains = false;
    let mut kept = Kept {
        text,
        vertical: run.vertical,
        operands: run.shown().1,
        written: &written,
        showing: Showing::default(),
        pen: run.placed,
    };
    let mut at = 0;
    for cut in cuts {
        kept.keep(at..cut.glyphs.start);
        at = cut.glyphs.end;
        let Some(value) = &cut.value else {
            continue;
        };
        let begins = written.get(cut.glyphs.start).ok_or_else(partly)?.from;
        let set = setter
            .set(&value.text, value.direction)
            .map_err(|lacks| lacking(rewrite.id(index), lacks, resources, name))?;
        gains |= set.gains();
        for warning in set.warnings(&rewrite.id(index)) {
            known.faces.warn(warning);
        }
        select(&mut dress, &set, rewrite, setter.size(), editor, scope);
        if !dress.fonts.is_empty() && dress.own.is_empty() {
            let font = Parameters::of(&[Parameter::Font]);
            dress.own = put_back(rewrite, index, state, font, editor, scope)?;
        }
        let (begin, end) = value.room;
        let left = end - begin - set.length(text, vertical);
        let number = along(begin + value.before * left, vertical);
        kept.go_to(&text.adjusted(&begins, number, vertical));
        kept.showing.glyphs(&set.glyphs, &dress, text);
        kept.pen = set.after(text, kept.pen, vertical);
    }
    kept.keep(at..written.len());
    let shown = Shown::of(state.graphics.clone(), kept.showing.finish());
    // What names a font the stream was not read with, or shows a code of one that says
    // more by then, cannot be run to see where it leaves the pen.
    Ok(match dress.fonts.is_empty() && !gains {
        true => shown,
        false => shown.ending(kept.pen),
    })
}

/// Has `dress` say what selects each font `set` is shown in at `size`, by a name
/// `scope` has or takes for it.
fn select(
    dress: &mut Dress,
    set: &Set,
    rewrite: &Rewrite<'_>,
    size: f64,
    editor: &DocumentEditor,
    scope: &mut Scope,
) {
    for font in set.fonts() {
        if dress.fonts.contains_key(&font) {
            continue;
        }
        if let Some(object) = rewrite.known.faces.object(font) {
            let name = scope.font(editor, Object::Ref(object));
            let operands = [Token::Name(name), Token::Number(size)];
            let mut selects = Vec::new();
            write_operation(&mut selects, &operands, b"Tf");
            dress.fonts.insert(font, selects);
        }
    }
}

/// A run's own operands being shown again, less what is cut out of them.
struct Kept<'k> {
    text: &'k TextState,
    vertical: bool,
    operands: &'k [Token],
    written: &'k [Written],
    showing: Showing,
    /// Where what is shown so far leaves the pen.
    pen: Matrix,
}

impl Kept<'_> {
    fn go_to(&mut self, place: &Matrix) {
        for number in numbers_to(self.text, &self.pen, place, self.vertical) {
            self.showing.number(number);
            self.pen = self.text.adjusted(&self.pen, number, self.vertical);
        }
    }

    /// Shows the glyphs at `places` where they stood, and moves on by the numbers
    /// after them to where the next stood.
    fn keep(&mut self, places: Range<usize>) {
        let kept = self.written.get(places.clone()).unwrap_or_default();
        let (Some(first), Some(last)) = (kept.first(), kept.last()) else {
            return;
        };
        self.go_to(&first.from);
        let next = self.written.get(places.end);
        let until = next.map_or(self.operands.len(), |next| next.string);
        for string in first.string..until.max(last.string + 1) {
            match self.operands.get(string) {
                Some(Token::Number(number)) => self.showing.number(*number),
                Some(Token::String(bytes)) if string <= last.string => {
                    let from = match string == first.string {
                        true => first.bytes.start,
                        false => 0,
                    };
                    let to = match string == last.string {
                        true => last.bytes.end,
                        false => bytes.len(),
                    };
                    self.showing.string(bytes.get(from..to).unwrap_or_default());
                }
                _ => {}
            }
        }
        // Where the interpreter had it, whichever way the numbers got there.
        self.pen = next.map_or_else(|| self.end(last), |next| next.from);
    }

    /// Where the numbers after the last glyph of all leave the pen.
    fn end(&self, last: &Written) -> Matrix {
        let after = self.operands.get(last.string + 1..).unwrap_or_default();
        let numbers = after.iter().filter_map(|operand| match operand {
            Token::Number(number) => Some(*number),
            _ => None,
        });
        numbers.fold(last.to, |pen, number| {
            self.text.adjusted(&pen, number, self.vertical)
        })
    }
}
