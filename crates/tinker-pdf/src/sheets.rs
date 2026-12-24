//! Pages a document is given of itself, filled with text from the top.
//!
//! A table of contents ([`crate::toc`]) and a summary of a review
//! ([`crate::review::Summary`]) are entries one after another, on as many pages as they
//! take, made for the document they are put in. An entry that a page has no more room for
//! starts the next, and one that is longer than a page is broken between its lines.

use std::sync::Arc;

use tinker_pdf_cos::build::{DocumentBuilder, PageBuilder};
use tinker_pdf_cos::viewer::{self, ReadingDirection};
use tinker_pdf_cos::{ArchivalRefusal, CosDocument, OpenError};

use crate::stamps::profile_of;
use crate::typeset::{BaseDirection, TextBox, TextStyle};
use crate::Alignment;

/// The part of a page that is filled.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Area {
    pub(crate) left: f64,
    /// Its upper edge, from the page's bottom.
    pub(crate) top: f64,
    pub(crate) width: f64,
    pub(crate) height: f64,
}

impl Area {
    /// What `margins`, at the left, the bottom, the right and the top, leave of a page of
    /// `size`: `None` where that is nothing.
    pub(crate) fn within(size: (f64, f64), margins: [f64; 4]) -> Option<Area> {
        let [left, bottom, right, top] = margins;
        let area = Area {
            left,
            top: size.1 - top,
            width: size.0 - left - right,
            height: size.1 - top - bottom,
        };
        let numbers = [area.left, area.top, area.width, area.height];
        let sound = numbers.iter().all(|value| value.is_finite());
        (sound && area.width > 0.0 && area.height > 0.0).then_some(area)
    }

    /// How far in something `depth` levels in starts, `indent` a level: never past the
    /// middle.
    pub(crate) fn start(&self, depth: u32, indent: f64) -> f64 {
        (f64::from(depth) * indent).clamp(0.0, self.width / 2.0)
    }

    /// The matrix (9.4.2) that has the upper left corner of the box of `laid` where it is on
    /// the page.
    pub(crate) fn corner<T>(&self, laid: &Laid<T>) -> [f64; 6] {
        [1.0, 0.0, 0.0, 1.0, laid.left, self.top - laid.top]
    }
}

/// A text to lay.
pub(crate) struct Piece<'a> {
    pub(crate) text: &'a str,
    pub(crate) style: &'a TextStyle,
    /// Where its box starts, from the left of the page, and how wide it is.
    pub(crate) left: f64,
    pub(crate) width: f64,
    pub(crate) alignment: Alignment,
}

/// A text on a page, or as much of a long one as is on it.
#[derive(Debug)]
pub(crate) struct Laid<T> {
    /// What it is of.
    pub(crate) of: T,
    /// Where its box starts, from the left of the page, and how far down the area.
    pub(crate) left: f64,
    pub(crate) top: f64,
    pub(crate) text: TextBox,
    /// Whether the text ends here.
    pub(crate) last: bool,
}

/// Pages being filled.
pub(crate) struct Sheets<T> {
    pages: Vec<Vec<Laid<T>>>,
    /// How high the part of a page is that is filled.
    height: f64,
    /// How far down it on the last page what is laid next starts.
    down: f64,
}

impl<T: Copy> Sheets<T> {
    /// A page with nothing on it, `height` points of which are to be filled.
    pub(crate) fn new(height: f64) -> Sheets<T> {
        Sheets {
            pages: vec![Vec::new()],
            height,
            down: 0.0,
        }
    }

    /// Lays `pieces`, which are what there is `of` one entry, one right under the other:
    /// `apart` points under what the page has, or on the next page where that has room for
    /// all of them and this one has not. What no page has room for goes on from one to the
    /// next, each piece broken between its lines.
    ///
    /// `None` where a page has no room for a line of one.
    pub(crate) fn add(&mut self, of: T, apart: f64, pieces: &[Piece<'_>]) -> Option<()> {
        if self.pages.last().is_some_and(|page| !page.is_empty()) {
            self.down += apart;
        }
        let whole = pieces.iter().map(|piece| piece.fill(0, self.height));
        let whole: Vec<TextBox> = whole.collect();
        let height: f64 = whole.iter().map(TextBox::height).sum();
        // A box may reach past its height by what rounding comes to, and is in it.
        let fits = match whole.as_slice() {
            [one] => one.overflow().is_none(),
            all => all.iter().all(|text| text.overflow().is_none()) && height <= self.height,
        };
        if fits {
            if self.down + height > self.height {
                self.turn();
            }
            for (piece, text) in pieces.iter().zip(whole) {
                self.push(of, piece.left, text);
            }
            return Some(());
        }
        for piece in pieces {
            let mut from = 0;
            loop {
                let part = piece.fill(from, self.height - self.down);
                let next = part.overflow();
                // Nothing goes on a page there is nothing on: none will.
                if part.lines().is_empty() && next.is_some() && self.down == 0.0 {
                    return None;
                }
                self.push(of, piece.left, part);
                let Some(next) = next else {
                    break;
                };
                from = next;
                self.turn();
            }
        }
        Some(())
    }

    /// The pages, and what is on each from its top.
    pub(crate) fn pages(self) -> Vec<Vec<Laid<T>>> {
        self.pages
    }

    fn push(&mut self, of: T, left: f64, text: TextBox) {
        if text.lines().is_empty() {
            return;
        }
        let top = self.down;
        self.down = top + text.height();
        if let Some(page) = self.pages.last_mut() {
            page.push(Laid {
                of,
                left,
                top,
                last: text.overflow().is_none(),
                text,
            });
        }
    }

    fn turn(&mut self) {
        self.pages.push(Vec::new());
        self.down = 0.0;
    }
}

impl Piece<'_> {
    /// The text from byte `from` on, in a box `height` points high.
    fn fill(&self, from: usize, height: f64) -> TextBox {
        self.style
            .fill_from(self.text, from, self.width, height, self.alignment)
    }
}

/// Why the pages were not made.
pub(crate) enum NotMade {
    /// Something of them could not be drawn, for no reason the builder states.
    NoRoom,
    /// The document claims to be PDF/A, and what was to be drawn is not allowed in one.
    Refused(Vec<ArchivalRefusal>),
    /// What was made could not be read.
    Unreadable(OpenError),
}

/// A document of a page of `size` for each of `sheets`, which `draw` draws, to be put into
/// `view`: as archival as that claims to be.
pub(crate) fn made<S>(
    view: &Arc<CosDocument>,
    size: (f64, f64),
    sheets: &[S],
    draw: impl Fn(&mut DocumentBuilder, &mut PageBuilder, &S) -> bool,
) -> Result<CosDocument, NotMade> {
    let mut builder = match profile_of(view) {
        Some(profile) => DocumentBuilder::archival(profile),
        None => DocumentBuilder::new(),
    };
    for sheet in sheets {
        let mut page = builder.begin_page(size.0, size.1);
        if !draw(&mut builder, &mut page, sheet) {
            return Err(match builder.refusals() {
                [] => NotMade::NoRoom,
                refusals => NotMade::Refused(refusals.to_vec()),
            });
        }
        builder.push_page(page);
    }
    CosDocument::open(builder.finish()).map_err(NotMade::Unreadable)
}

/// Whether text of `direction` put into `view` starts at the right of a page: where the
/// direction is left to the text, what the document's viewer preferences say it reads in
/// (12.2).
pub(crate) fn is_mirrored(direction: BaseDirection, view: &CosDocument) -> bool {
    match direction {
        BaseDirection::RightToLeft => true,
        BaseDirection::LeftToRight => false,
        BaseDirection::Auto => {
            let preferences = viewer::viewer_preferences(view);
            preferences.direction == Some(ReadingDirection::RightToLeft)
        }
    }
}

/// `text` on one line: each run of spaces, line ends and other controls in it a space, and
/// none at its ends.
pub(crate) fn on_one_line(text: &str) -> String {
    let apart = |c: char| c == ' ' || c.is_control() || matches!(c, '\u{2028}' | '\u{2029}');
    let words = text.split(apart).filter(|word| !word.is_empty());
    words.collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_is_put_on_one_line() {
        for (text, line) in [
            ("Part One", "Part One"),
            (
                "  1\tIntroduction\r\nand scope ",
                "1 Introduction and scope",
            ),
            ("a\u{2028}b\u{2029}c\u{0}d", "a b c d"),
            // A space that is no plain one is the text's own.
            ("10\u{a0}km\u{3000}", "10\u{a0}km\u{3000}"),
            (" \n ", ""),
        ] {
            assert_eq!(on_one_line(text), line, "{text:?}");
        }
    }
}
