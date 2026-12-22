//! Glyphs taken out of a run and a text shown in their place, the run's other
//! glyphs staying as they are, where they are
//! (`docs/design/page-objects.md`, "Text found on a line").

use std::ops::Range;

use tinker_pdf_content::objects::DrawnState;
use tinker_pdf_content::{state_after, Matrix, TextRenderMode, TextState, Token};
use tinker_pdf_shape::bidi::BaseDirection;

use super::remove::numbers_to;
use super::rewrite::Rewrite;
use super::setting::{set, SetGlyph, Showing};
use super::stretch::{written, Written};
use super::text::{lacking, Run, Shown};
use super::{EditError, ObjectKind};
use crate::resources::PageResources;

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
    let seen = text.render_mode != TextRenderMode::Invisible;
    let finds = resources.codes(name, |codes| codes.finds(&own.glyphs, seen));
    let mut finds = finds.ok_or_else(partly)?;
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
        let set = set(resources, name, value, &mut finds, run.vertical)
            .map_err(|lacks| lacking(rewrite.id(index), lacks, resources, name))?;
        let mut shows = Showing::default();
        shows.glyphs(&set);
        let shows = shows.finish();
        let work = rewrite.known.work().map(|work| &**work);
        let shown_from = |pen: Matrix| {
            let fonts: &PageResources = resources;
            let from = (pen, run.after.line);
            state_after(&shows, &state.graphics, from, fonts, work).1 .0
        };
        let (begin, end) = value.room;
        let left = end - begin - ems(&shown_from(Matrix::IDENTITY), &set, text, run.vertical);
        let number = along(begin + value.before * left, run.vertical);
        kept.go_to(&text.adjusted(&begins, number, run.vertical));
        kept.showing.glyphs(&set);
        kept.pen = shown_from(kept.pen);
    }
    kept.keep(at..written.len());
    Ok(Shown::of(state.graphics.clone(), kept.showing.finish()))
}

/// How wide `set` is in ems, the pen after it at `after` from where it began: as
/// far as it moves the pen, less the spacing after the last glyph.
fn ems(after: &Matrix, set: &[SetGlyph], text: &TextState, vertical: bool) -> f64 {
    let moved = match vertical {
        true => -after.f,
        false => after.e / text.horizontal_scale,
    };
    let last = set.last().map_or(0, |glyph| glyph.code.code);
    let word = if last == 32 && !vertical {
        text.word_spacing
    } else {
        0.0
    };
    let spacing = (text.char_spacing + word) * if vertical { -1.0 } else { 1.0 };
    (moved - spacing) / text.size
}

/// The number of a `TJ` that moves the pen on by `ems` (9.4.3), in the writing
/// mode asked for, to a thousandth of its unit.
fn along(ems: f64, vertical: bool) -> f64 {
    // What is subtracted goes back along a line, and down a column.
    let number = if vertical { ems } else { -ems } * 1000.0;
    (number * 1000.0).round() / 1000.0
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
