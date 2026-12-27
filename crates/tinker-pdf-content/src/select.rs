//! Selection between two points (`docs/design/selection.md`): each point
//! hit-tested to the nearest character, the characters between the two in
//! reading order, the ends snapped out to a character, a UAX #29 word or a
//! line, and each line's selected characters boxed as one quad per run along
//! its baseline.
//!
//! Every rule reads the [`TextPage`] it is handed, so a selection agrees with
//! the search and the extraction that read the same page. Points are in the
//! space the page's quads are in — default user space for a page
//! `Page::text` read, `y` upward, `/Rotate` not applied — so a selection's
//! quads come back in the space of the points that made them.
//!
//! # The hit test
//!
//! A point hits the character whose quad is nearest it: the Euclidean
//! distance to the quad as a convex quadrilateral, zero inside it or on its
//! edge, compared squared so that no root is taken. Two quads at one distance
//! — a point inside two kerned glyphs' overlap — go to the character whose
//! quad's centre (the centre of [`Quad::bounds`]) is nearer, and then to the
//! one earlier in reading order. A point beside every line hits the nearest
//! character however far it is, so a drag from a margin starts at the line's
//! first character; a point so far that the squared distances overflow is a
//! tie among them all, and goes to the first character in reading order. A
//! page with no character, and a point with a coordinate that is not a
//! number, hit nothing; a character whose quad is not finite is never hit.
//!
//! # The range and the snaps
//!
//! The characters between two positions are every character from the earlier
//! to the later, both included, in reading order — blocks in the page's
//! order, lines in their block's, and each line's characters in its order,
//! logical order for a page read through `Page::text` (ruling 14). The
//! earlier is the one whose block, line and character are smaller, so the
//! order the two points come in changes nothing. [`Snap::Word`] moves the
//! earlier end back and the later end on to the edges of the UAX #29 segment
//! holding each — a word, a run of spaces or a mark of punctuation, each one
//! unit, mapped to characters as [`TextLine::words`] maps them, so a
//! character a segment edge falls inside counts whole — and [`Snap::Line`]
//! to their lines' first and last characters. A snap never crosses a line.
//!
//! # The quads
//!
//! A line's selected characters are put in order along the line, by where
//! each one's quad's centre falls on the line's progression: the direction
//! from its first character's origin to its last's, or for a line of one
//! character its quad's lower edge. Characters consecutive in that order with
//! no unselected character of the line between them are a run, and a run's
//! quad is the smallest quad whose sides run along and across its first
//! character's baseline enclosing its characters' quads — so a turned line
//! gets turned quads, a line wholly selected is one quad, and a selection
//! that ends inside a right-to-left run of a left-to-right line gets a quad
//! for each part the reader sees highlighted. The quads are listed line by
//! line in reading order, and within a line in order along it.
//!
//! # Copy
//!
//! [`TextPage::selection_text`] is a selection's characters' texts, each line's
//! in its order — logical order for a page `Page::text` read (ruling 14) —
//! and every line from the selection's first to its last joined by one line
//! feed, U+000A, with none after the last: so a selection of a whole page
//! copies `plain_text()` less its last line feed, since the page's text puts
//! no blank line between blocks either. [`TextPage::rectangle_text`] is the
//! characters inside a rectangle by the rectangle rule
//! (`docs/design/extraction-options.md`, option 8; [`crate::text::inside`]) —
//! the centre of a character's quad's enclosing rectangle inside it, edges
//! included, and nothing inside a rectangle with a coordinate that is not a
//! number — in reading order, joined as a selection's are, a line holding
//! none of them contributing nothing. A copy is the characters the page
//! draws: nothing is rejoined, folded or added.
//!
//! A hit reads every character once; a selection reads each selected
//! character a constant number of times and sorts each line it touches
//! along the line; a copy reads each character it copies once, and a
//! rectangle every character once. Every comparison is of numbers the page
//! holds, ties broken by order, so the answers are the same on every target.

use crate::text::{inside, Quad, TextLine, TextPage};
use crate::words::{oriented_union, segments};

/// How far a selection's ends reach.
///
/// ```
/// # use tinker_pdf_content::{interpret, FontSource, Matrix, TextDevice, TextPage};
/// # struct Fonts;
/// # impl FontSource for Fonts {
/// #     fn decode(&self, _: &[u8], codes: &[u8]) -> Vec<(u32, String, f64)> {
/// #         codes.iter().map(|&c| (c.into(), char::from(c).to_string(), 500.0)).collect()
/// #     }
/// #     fn vertical_metrics(&self, _: &[u8], _: u32) -> (f64, f64, f64) {
/// #         (0.0, 880.0, -1000.0)
/// #     }
/// # }
/// # let mut device = TextDevice::new();
/// # let content = b"BT /F1 10 Tf 20 700 Td (Paid on 9 March) Tj ET";
/// # interpret(content, Matrix::IDENTITY, &mut device, &Fonts);
/// # let text: TextPage = device.finish();
/// use tinker_pdf_content::Snap;
///
/// // A click on the "i" of "Paid on 9 March", and what each snap makes of it.
/// let at = (32.0, 703.0);
/// let copied = |snap: Snap| {
///     let selection = text.select(at, at, snap)?;
///     Some(text.selection_text(&selection))
/// };
/// assert_eq!(copied(Snap::Character).as_deref(), Some("i"));
/// assert_eq!(copied(Snap::Word).as_deref(), Some("Paid"));
/// assert_eq!(copied(Snap::Line).as_deref(), Some("Paid on 9 March"));
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Snap {
    /// The ends are the characters the points hit.
    #[default]
    Character,
    /// The ends reach out to the UAX #29 segments holding them: a word, a
    /// run of spaces or a mark of punctuation.
    Word,
    /// The ends reach out to their lines' first and last characters.
    Line,
}

/// A character of a page, by where it is: an index into
/// [`TextPage::blocks`], into that block's `lines` and into that line's
/// `chars`. Valid exactly for the page that handed it out. Its order is
/// reading order.
///
/// ```
/// # use tinker_pdf_content::{interpret, FontSource, Matrix, TextDevice, TextPage};
/// # struct Fonts;
/// # impl FontSource for Fonts {
/// #     fn decode(&self, _: &[u8], codes: &[u8]) -> Vec<(u32, String, f64)> {
/// #         codes.iter().map(|&c| (c.into(), char::from(c).to_string(), 500.0)).collect()
/// #     }
/// #     fn vertical_metrics(&self, _: &[u8], _: u32) -> (f64, f64, f64) {
/// #         (0.0, 880.0, -1000.0)
/// #     }
/// # }
/// # let mut device = TextDevice::new();
/// # let content = b"BT /F1 10 Tf 20 700 Td (Paid on 9 March) Tj 0 -14 Td (by Ada) Tj ET";
/// # interpret(content, Matrix::IDENTITY, &mut device, &Fonts);
/// # let text: TextPage = device.finish();
/// use tinker_pdf_content::TextPosition;
///
/// // A point on the first letter of the second line.
/// let hit = text.hit((22.0, 689.0)).ok_or("there is no text")?;
/// assert_eq!(hit, TextPosition { block: 0, line: 1, char: 0 });
/// assert_eq!(text.blocks()[hit.block].lines[hit.line].chars[hit.char].text, "b");
/// // It is read after all of the first.
/// assert!(hit > TextPosition { block: 0, line: 0, char: 14 });
/// # Ok::<(), &str>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TextPosition {
    /// The block.
    pub block: usize,
    /// The line, within the block.
    pub line: usize,
    /// The character, within the line.
    pub char: usize,
}

/// The characters between two positions, snapped, and the quads that box
/// them.
///
/// ```
/// # use tinker_pdf_content::{interpret, FontSource, Matrix, TextDevice, TextPage};
/// # struct Fonts;
/// # impl FontSource for Fonts {
/// #     fn decode(&self, _: &[u8], codes: &[u8]) -> Vec<(u32, String, f64)> {
/// #         codes.iter().map(|&c| (c.into(), char::from(c).to_string(), 500.0)).collect()
/// #     }
/// #     fn vertical_metrics(&self, _: &[u8], _: u32) -> (f64, f64, f64) {
/// #         (0.0, 880.0, -1000.0)
/// #     }
/// # }
/// # let mut device = TextDevice::new();
/// # let content = b"BT /F1 10 Tf 20 700 Td (Paid on 9 March) Tj 0 -14 Td (by Ada) Tj ET";
/// # interpret(content, Matrix::IDENTITY, &mut device, &Fonts);
/// # let text: TextPage = device.finish();
/// use tinker_pdf_content::{Selection, Snap};
///
/// // Drawn upwards, from "Ada" on the second line to "March" on the first.
/// let drawn: Selection = text.select((42.0, 689.0), (85.0, 703.0), Snap::Word).ok_or("no text")?;
/// assert!(drawn.start < drawn.end);
/// assert_eq!((drawn.start.line, drawn.start.char), (0, 10));
/// assert_eq!(text.selection_text(&drawn), "March\nby Ada");
/// # Ok::<(), &str>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct Selection {
    /// The earlier end, after the snap.
    pub start: TextPosition,
    /// The later end, after the snap.
    pub end: TextPosition,
    /// One quad for each run of selected characters contiguous along a
    /// line's baseline, line by line in reading order and within a line in
    /// order along it.
    pub quads: Vec<SelectionQuad>,
}

/// One quad of a [`Selection`], with the line whose run it boxes.
///
/// ```
/// # use tinker_pdf_content::{interpret, FontSource, Matrix, TextDevice, TextPage};
/// # struct Fonts;
/// # impl FontSource for Fonts {
/// #     fn decode(&self, _: &[u8], codes: &[u8]) -> Vec<(u32, String, f64)> {
/// #         codes.iter().map(|&c| (c.into(), char::from(c).to_string(), 500.0)).collect()
/// #     }
/// #     fn vertical_metrics(&self, _: &[u8], _: u32) -> (f64, f64, f64) {
/// #         (0.0, 880.0, -1000.0)
/// #     }
/// # }
/// # let mut device = TextDevice::new();
/// # let content = b"BT /F1 10 Tf 20 700 Td (Paid on 9 March) Tj 0 -14 Td (by Ada) Tj ET";
/// # interpret(content, Matrix::IDENTITY, &mut device, &Fonts);
/// # let text: TextPage = device.finish();
/// use tinker_pdf_content::{SelectionQuad, Snap};
///
/// // What is lit of each line of a selection from "March" to "Ada", below it.
/// let selection = text.select((72.0, 703.0), (48.0, 689.0), Snap::Word).ok_or("no text")?;
/// let lit = selection.quads.iter();
/// let lit: Vec<_> = lit.map(|SelectionQuad { line, quad, .. }| (*line, quad.bounds())).collect();
/// assert_eq!(lit, [(0, (70.0, 698.0, 95.0, 708.0)), (1, (20.0, 684.0, 50.0, 694.0))]);
/// # Ok::<(), &str>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SelectionQuad {
    /// The line's block.
    pub block: usize,
    /// The line, within the block.
    pub line: usize,
    /// The run's quad.
    pub quad: Quad,
}

impl TextPage {
    /// The character nearest `point`, or `None` for a page with no character
    /// whose quad is finite and for a point with a coordinate that is not a
    /// number (the module documentation, "The hit test").
    ///
    /// ```
    /// # use tinker_pdf_content::{interpret, FontSource, Matrix, TextDevice, TextPage};
    /// # struct Fonts;
    /// # impl FontSource for Fonts {
    /// #     fn decode(&self, _: &[u8], codes: &[u8]) -> Vec<(u32, String, f64)> {
    /// #         codes.iter().map(|&c| (c.into(), char::from(c).to_string(), 500.0)).collect()
    /// #     }
    /// #     fn vertical_metrics(&self, _: &[u8], _: u32) -> (f64, f64, f64) {
    /// #         (0.0, 880.0, -1000.0)
    /// #     }
    /// # }
    /// # let mut device = TextDevice::new();
    /// # let content = b"BT /F1 10 Tf 20 700 Td (Paid on 9 March) Tj ET";
    /// # interpret(content, Matrix::IDENTITY, &mut device, &Fonts);
    /// # let text: TextPage = device.finish();
    /// use tinker_pdf_content::Snap;
    ///
    /// // Points in the margins on either side of a line hit its ends.
    /// let from = text.hit((2.0, 703.0)).ok_or("there is no text")?;
    /// let to = text.hit((400.0, 703.0)).ok_or("there is no text")?;
    /// let line = text.select_between(from, to, Snap::Character).ok_or("the page has both")?;
    /// assert_eq!(text.selection_text(&line), "Paid on 9 March");
    /// # Ok::<(), &str>(())
    /// ```
    #[must_use]
    pub fn hit(&self, point: (f64, f64)) -> Option<TextPosition> {
        if !point.0.is_finite() || !point.1.is_finite() {
            return None;
        }
        // The nearest so far: its distance and its centre's, squared, and
        // where it is. Only a strictly nearer character replaces it, so a tie
        // keeps the one earlier in reading order.
        let mut nearest: Option<(f64, f64, TextPosition)> = None;
        for (block, b) in self.blocks().iter().enumerate() {
            for (line, l) in b.lines.iter().enumerate() {
                for (char, c) in l.chars.iter().enumerate() {
                    if !c.quad.is_finite() {
                        continue;
                    }
                    let distance = finite_or_far(distance_squared(&c.quad, point));
                    let (x0, y0, x1, y1) = c.quad.bounds();
                    let centre = finite_or_far(squared(
                        (x0 + x1) / 2.0 - point.0,
                        (y0 + y1) / 2.0 - point.1,
                    ));
                    let nearer = nearest
                        .is_none_or(|(d, k, _)| distance < d || (distance == d && centre < k));
                    if nearer {
                        nearest = Some((distance, centre, TextPosition { block, line, char }));
                    }
                }
            }
        }
        nearest.map(|(_, _, position)| position)
    }

    /// The selection between the characters `from` and `to` hit, snapped as
    /// `snap` says; `None` where either point hits nothing.
    ///
    /// ```
    /// # use tinker_pdf_content::{interpret, FontSource, Matrix, TextDevice, TextPage};
    /// # struct Fonts;
    /// # impl FontSource for Fonts {
    /// #     fn decode(&self, _: &[u8], codes: &[u8]) -> Vec<(u32, String, f64)> {
    /// #         codes.iter().map(|&c| (c.into(), char::from(c).to_string(), 500.0)).collect()
    /// #     }
    /// #     fn vertical_metrics(&self, _: &[u8], _: u32) -> (f64, f64, f64) {
    /// #         (0.0, 880.0, -1000.0)
    /// #     }
    /// # }
    /// # let mut device = TextDevice::new();
    /// # let content = b"BT /F1 10 Tf 20 700 Td (Paid on 9 March) Tj 0 -14 Td (by Ada) Tj ET";
    /// # interpret(content, Matrix::IDENTITY, &mut device, &Fonts);
    /// # let text: TextPage = device.finish();
    /// use tinker_pdf_content::Snap;
    ///
    /// // A drag from the middle of "March" to the middle of "Ada" takes the words whole.
    /// let selection = text.select((85.0, 703.0), (42.0, 689.0), Snap::Word).ok_or("no text")?;
    /// assert_eq!(text.selection_text(&selection), "March\nby Ada");
    /// # Ok::<(), &str>(())
    /// ```
    #[must_use]
    pub fn select(&self, from: (f64, f64), to: (f64, f64), snap: Snap) -> Option<Selection> {
        self.select_between(self.hit(from)?, self.hit(to)?, snap)
    }

    /// The selection between the characters at `from` and `to`, in either
    /// order, snapped as `snap` says; `None` where the page holds no
    /// character at either.
    #[must_use]
    pub fn select_between(
        &self,
        from: TextPosition,
        to: TextPosition,
        snap: Snap,
    ) -> Option<Selection> {
        self.line_of(from)?.chars.get(from.char)?;
        self.line_of(to)?.chars.get(to.char)?;
        let (mut start, mut end) = if from <= to { (from, to) } else { (to, from) };
        let first = self.line_of(start)?;
        let last = self.line_of(end)?;
        match snap {
            Snap::Character => {}
            Snap::Word => {
                start.char = segment_start(first, start.char);
                end.char = segment_end(last, end.char);
            }
            Snap::Line => {
                start.char = 0;
                end.char = last.chars.len().saturating_sub(1);
            }
        }
        let mut quads = Vec::new();
        for block in start.block..=end.block {
            let lines = &self.blocks().get(block)?.lines;
            let from_line = if block == start.block { start.line } else { 0 };
            let to_line = if block == end.block {
                end.line
            } else {
                lines.len().saturating_sub(1)
            };
            for line in from_line..=to_line {
                let Some(l) = lines.get(line) else {
                    continue;
                };
                let Some(last_char) = l.chars.len().checked_sub(1) else {
                    continue;
                };
                let here = (block, line);
                let from_char = if here == (start.block, start.line) {
                    start.char
                } else {
                    0
                };
                let to_char = if here == (end.block, end.line) {
                    end.char
                } else {
                    last_char
                };
                quads.extend(
                    runs(l, from_char, to_char)
                        .into_iter()
                        .map(|quad| SelectionQuad { block, line, quad }),
                );
            }
        }
        Some(Selection { start, end, quads })
    }

    /// The text of `selection`, copied (the module documentation, "Copy"):
    /// its characters' texts line by line in reading order, each line's in
    /// its order, the lines from its first to its last joined by a line feed
    /// with none after the last. A selection whose ends the page does not
    /// hold — one another page made — copies the characters it does hold
    /// between them.
    #[must_use]
    pub fn selection_text(&self, selection: &Selection) -> String {
        let (start, end) = (selection.start, selection.end);
        let mut out = String::new();
        let mut first = true;
        for (block, b) in self.blocks().iter().enumerate() {
            if block < start.block || block > end.block {
                continue;
            }
            for (line, l) in b.lines.iter().enumerate() {
                let here = (block, line);
                if here < (start.block, start.line) || here > (end.block, end.line) {
                    continue;
                }
                if !first {
                    out.push('\n');
                }
                first = false;
                for (char, c) in l.chars.iter().enumerate() {
                    let at = TextPosition { block, line, char };
                    if start <= at && at <= end {
                        out.push_str(&c.text);
                    }
                }
            }
        }
        out
    }

    /// The text of the characters inside `rect`, `(x0, y0, x1, y1)` in the
    /// space the page's quads are in, by the rectangle rule (the module
    /// documentation, "Copy"): in reading order, each line's in its order,
    /// the lines holding any of them joined by a line feed with none after
    /// the last. A rectangle with a coordinate that is not a number, or whose
    /// far edge is below its near one, holds nothing.
    ///
    /// ```
    /// # use tinker_pdf_content::{interpret, FontSource, Matrix, TextDevice, TextPage};
    /// # struct Fonts;
    /// # impl FontSource for Fonts {
    /// #     fn decode(&self, _: &[u8], codes: &[u8]) -> Vec<(u32, String, f64)> {
    /// #         codes.iter().map(|&c| (c.into(), char::from(c).to_string(), 500.0)).collect()
    /// #     }
    /// #     fn vertical_metrics(&self, _: &[u8], _: u32) -> (f64, f64, f64) {
    /// #         (0.0, 880.0, -1000.0)
    /// #     }
    /// # }
    /// # let mut device = TextDevice::new();
    /// # let content = b"BT /F1 10 Tf 20 700 Td (Paper 4.20) Tj 0 -14 Td (Ink   1.80) Tj ET";
    /// # interpret(content, Matrix::IDENTITY, &mut device, &Fonts);
    /// # let text: TextPage = device.finish();
    /// // A rectangle drawn round the prices of "Paper 4.20" and "Ink   1.80".
    /// assert_eq!(text.rectangle_text((48.0, 680.0, 80.0, 712.0)), "4.20\n1.80");
    /// ```
    #[must_use]
    pub fn rectangle_text(&self, rect: (f64, f64, f64, f64)) -> String {
        let mut out = String::new();
        let mut first = true;
        for line in self.lines() {
            let mut kept = line
                .chars
                .iter()
                .filter(|c| inside(rect, &c.quad))
                .peekable();
            if kept.peek().is_none() {
                continue;
            }
            if !first {
                out.push('\n');
            }
            first = false;
            for c in kept {
                out.push_str(&c.text);
            }
        }
        out
    }

    /// The line `position` is in, where the page has it.
    fn line_of(&self, position: TextPosition) -> Option<&TextLine> {
        self.blocks().get(position.block)?.lines.get(position.line)
    }
}

/// `x² + y²`.
fn squared(x: f64, y: f64) -> f64 {
    x * x + y * y
}

/// A distance that overflowed, or came out of an overflow as not a number,
/// counts as farther than any other.
fn finite_or_far(distance: f64) -> f64 {
    if distance.is_nan() {
        f64::INFINITY
    } else {
        distance
    }
}

/// The squared distance from `point` to `quad` as a convex quadrilateral:
/// zero inside it or on its edge, otherwise to the nearest of its edges. A
/// quad with no area — a glyph with no advance — is its edges.
fn distance_squared(quad: &Quad, point: (f64, f64)) -> f64 {
    let corners = [quad.ll, quad.lr, quad.ur, quad.ul];
    // Inside where the point is on one side of every edge, or on an edge:
    // the side of each edge is the sign of a cross product, and a point on
    // the line of every edge is the case of a quad with no area.
    let mut side = 0.0f64;
    let mut inside = true;
    for (at, &a) in corners.iter().enumerate() {
        let b = corners[(at + 1) % corners.len()];
        let cross = (b.0 - a.0) * (point.1 - a.1) - (b.1 - a.1) * (point.0 - a.0);
        if cross != 0.0 {
            if side != 0.0 && cross.signum() != side {
                inside = false;
                break;
            }
            side = cross.signum();
        }
    }
    if inside && side != 0.0 {
        return 0.0;
    }
    corners
        .iter()
        .enumerate()
        .map(|(at, &a)| segment_distance_squared(a, corners[(at + 1) % corners.len()], point))
        .fold(f64::INFINITY, f64::min)
}

/// The squared distance from `point` to the segment from `a` to `b`.
fn segment_distance_squared(a: (f64, f64), b: (f64, f64), point: (f64, f64)) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let length = squared(dx, dy);
    let along = if length > 0.0 {
        (((point.0 - a.0) * dx + (point.1 - a.1) * dy) / length).clamp(0.0, 1.0)
    } else {
        0.0
    };
    squared(a.0 + along * dx - point.0, a.1 + along * dy - point.1)
}

/// The first character of the UAX #29 segment holding character `char` of
/// `line`: of the first such segment, where a segment edge falls inside the
/// character. A character in no segment, one whose text is empty, is its own.
fn segment_start(line: &TextLine, char: usize) -> usize {
    segments(line)
        .into_iter()
        .find(|segment| segment.chars.contains(&char))
        .map_or(char, |segment| segment.chars.start)
}

/// The last character of the UAX #29 segment holding character `char` of
/// `line`: of the last such segment.
fn segment_end(line: &TextLine, char: usize) -> usize {
    segments(line)
        .into_iter()
        .rev()
        .find(|segment| segment.chars.contains(&char))
        .map_or(char, |segment| segment.chars.end.saturating_sub(1))
}

/// The line's progression: the direction from its first character's origin
/// to its last's, or, where those coincide or there is one character, its
/// first character's lower edge, from `ll` to `lr`. Unscaled: only the order
/// of projections onto it is read.
fn progression(line: &TextLine) -> (f64, f64) {
    let direction = |a: (f64, f64), b: (f64, f64)| {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        (dx.is_finite() && dy.is_finite() && (dx != 0.0 || dy != 0.0)).then_some((dx, dy))
    };
    let along_chars = match (line.chars.first(), line.chars.last()) {
        (Some(first), Some(last)) if line.chars.len() > 1 => direction(first.origin, last.origin),
        _ => None,
    };
    along_chars
        .or_else(|| {
            line.chars
                .first()
                .and_then(|first| direction(first.quad.ll, first.quad.lr))
        })
        .unwrap_or((1.0, 0.0))
}

/// The quads of the runs of `line`'s characters `first..=last` along it.
fn runs(line: &TextLine, first: usize, last: usize) -> Vec<Quad> {
    let (ux, uy) = progression(line);
    let mut along: Vec<(f64, usize)> = line
        .chars
        .iter()
        .enumerate()
        .map(|(at, c)| {
            let (x0, y0, x1, y1) = c.quad.bounds();
            ((x0 + x1) / 2.0 * ux + (y0 + y1) / 2.0 * uy, at)
        })
        .collect();
    along.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let mut quads = Vec::new();
    let mut run: Vec<Quad> = Vec::new();
    for (_, at) in along {
        if (first..=last).contains(&at) {
            if let Some(c) = line.chars.get(at) {
                run.push(c.quad);
            }
        } else if !run.is_empty() {
            quads.extend(oriented_union(run.drain(..)));
        }
    }
    quads.extend(oriented_union(run.into_iter()));
    quads
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::{TextBlock, TextChar, WritingMode};

    /// A character's box on a baseline through `origin` in the unit direction
    /// `(cos, sin)`, `along` units along it and `width` wide, ten tall with
    /// two below the baseline.
    fn turned(origin: (f64, f64), (cos, sin): (f64, f64), along: f64, width: f64) -> Quad {
        let at = |s: f64, t: f64| (origin.0 + s * cos - t * sin, origin.1 + s * sin + t * cos);
        Quad {
            ll: at(along, -2.0),
            lr: at(along + width, -2.0),
            ul: at(along, 8.0),
            ur: at(along + width, 8.0),
        }
    }

    fn ch(text: &str, quad: Quad) -> TextChar {
        TextChar {
            flags: Default::default(),
            inserted: false,
            show: None,
            text: text.to_string(),
            quad,
            size: 10.0,
            origin: (quad.ll.0, quad.ll.1),
            mcid: None,
            stream: 0,
            font: None,
            stated: None,
            artifact: false,
            glyph: None,
            lang: None,
        }
    }

    /// A line of `text`, a character a glyph five wide, from `origin` along
    /// `direction`.
    fn line(text: &str, origin: (f64, f64), direction: (f64, f64)) -> TextLine {
        let chars: Vec<TextChar> = text
            .chars()
            .enumerate()
            .map(|(i, c)| {
                ch(
                    &c.to_string(),
                    turned(origin, direction, i as f64 * 5.0, 5.0),
                )
            })
            .collect();
        TextLine {
            quad: chars
                .first()
                .map_or(turned(origin, direction, 0.0, 0.0), |c| c.quad),
            text: text.to_string(),
            chars,
            wmode: WritingMode::Horizontal,
            rtl: false,
            size: 10.0,
        }
    }

    fn page(blocks: Vec<Vec<TextLine>>) -> TextPage {
        TextPage::new(
            blocks
                .into_iter()
                .map(|lines| TextBlock {
                    quad: lines
                        .first()
                        .map_or(turned((0.0, 0.0), (1.0, 0.0), 0.0, 0.0), |l| l.quad),
                    lines,
                    align: None,
                })
                .collect(),
            Default::default(),
            Vec::new(),
            Vec::new(),
        )
    }

    const RIGHT: (f64, f64) = (1.0, 0.0);

    fn at(block: usize, line: usize, char: usize) -> TextPosition {
        TextPosition { block, line, char }
    }

    /// The distance is zero inside a quad and on its edge, and to the nearest
    /// edge outside it, a turned quad and one with no area alike.
    #[test]
    fn the_distance_is_to_the_quad_as_a_quadrilateral() {
        let square = turned((0.0, 0.0), RIGHT, 0.0, 10.0);
        assert_eq!(distance_squared(&square, (5.0, 3.0)), 0.0);
        assert_eq!(distance_squared(&square, (10.0, 8.0)), 0.0, "a corner");
        assert_eq!(distance_squared(&square, (5.0, -2.0)), 0.0, "an edge");
        assert_eq!(distance_squared(&square, (13.0, 3.0)), 9.0);
        assert_eq!(
            distance_squared(&square, (13.0, 12.0)),
            25.0,
            "past a corner"
        );
        // A quarter turn: the box stands on its edge along the y axis.
        let up = turned((0.0, 0.0), (0.0, 1.0), 0.0, 10.0);
        assert_eq!(distance_squared(&up, (-3.0, 5.0)), 0.0);
        assert_eq!(distance_squared(&up, (-3.0, 12.0)), 4.0);
        // No advance: a segment, which a point on its line but past it is
        // not inside.
        let flat = Quad {
            ll: (0.0, 0.0),
            lr: (0.0, 0.0),
            ul: (0.0, 10.0),
            ur: (0.0, 10.0),
        };
        assert_eq!(distance_squared(&flat, (0.0, 5.0)), 0.0);
        assert_eq!(distance_squared(&flat, (0.0, 14.0)), 16.0);
        assert_eq!(distance_squared(&flat, (3.0, 5.0)), 9.0);
    }

    /// A page with nothing, a point that is not a number, and a position the
    /// page does not hold answer nothing; a point hits the nearest character.
    #[test]
    fn what_is_not_there_is_not_hit() {
        assert_eq!(page(Vec::new()).hit((0.0, 0.0)), None);
        let p = page(vec![vec![line("abc", (0.0, 0.0), RIGHT)]]);
        assert_eq!(p.hit((f64::NAN, 0.0)), None);
        assert_eq!(p.hit((0.0, f64::INFINITY)), None);
        assert_eq!(p.hit((7.0, 3.0)), Some(at(0, 0, 1)));
        assert_eq!(p.hit((-100.0, 3.0)), Some(at(0, 0, 0)));
        assert_eq!(p.hit((1e6, 3.0)), Some(at(0, 0, 2)));
        // So far that every squared distance overflows: none is nearer, and
        // the tie goes to reading order.
        assert_eq!(p.hit((1e300, 1e300)), Some(at(0, 0, 0)));
        assert!(p
            .select_between(at(0, 0, 3), at(0, 0, 0), Snap::Character)
            .is_none());
        assert!(p
            .select_between(at(0, 1, 0), at(0, 0, 0), Snap::Character)
            .is_none());
        assert!(p
            .select_between(at(1, 0, 0), at(0, 0, 0), Snap::Character)
            .is_none());
    }

    /// A selection in either order is one selection; within a line it is one
    /// quad, from its first selected character's box to its last's; across
    /// lines and blocks it is a quad a line, in reading order.
    #[test]
    fn a_range_is_its_characters_in_reading_order() {
        let p = page(vec![
            vec![
                line("abcd", (0.0, 100.0), RIGHT),
                line("efgh", (0.0, 80.0), RIGHT),
            ],
            vec![line("ijkl", (0.0, 10.0), RIGHT)],
        ]);
        let forward = p.select_between(at(0, 0, 2), at(1, 0, 1), Snap::Character);
        let backward = p.select_between(at(1, 0, 1), at(0, 0, 2), Snap::Character);
        assert_eq!(forward, backward);
        let selection = forward.expect("a selection");
        assert_eq!((selection.start, selection.end), (at(0, 0, 2), at(1, 0, 1)));
        let lines: Vec<(usize, usize)> =
            selection.quads.iter().map(|q| (q.block, q.line)).collect();
        assert_eq!(lines, [(0, 0), (0, 1), (1, 0)]);
        let [first, middle, last] = [0, 1, 2].map(|i| selection.quads[i].quad);
        assert_eq!((first.ll, first.ur), ((10.0, 98.0), (20.0, 108.0)));
        assert_eq!((middle.ll, middle.ur), ((0.0, 78.0), (20.0, 88.0)));
        assert_eq!((last.ll, last.ur), ((0.0, 8.0), (10.0, 18.0)));
    }

    /// A vertical column's progression runs down it, and a line of one
    /// character runs along its lower edge.
    #[test]
    fn a_column_progresses_down_and_a_lone_character_along_its_edge() {
        let down = line("abc", (0.0, 100.0), (0.0, -1.0));
        let (dx, dy) = progression(&down);
        assert!(dx == 0.0 && dy < 0.0, "{dx} {dy}");
        let lone = line("a", (0.0, 0.0), (0.0, 1.0));
        assert_eq!(progression(&lone), (0.0, 5.0));
        // Unselected characters between selected ones along the column part
        // their runs.
        assert_eq!(runs(&down, 0, 2).len(), 1);
    }

    /// A selection copies its characters line by line in reading order, a
    /// line feed between two lines and none after the last; the whole page
    /// copies `plain_text()` less its last line feed, the lines of two
    /// blocks joined by one line feed, as the page's text joins them.
    #[test]
    fn a_selection_copies_its_lines_in_reading_order() {
        let p = page(vec![
            vec![
                line("abcd", (0.0, 100.0), RIGHT),
                line("efgh", (0.0, 80.0), RIGHT),
            ],
            vec![line("ijkl", (0.0, 10.0), RIGHT)],
        ]);
        let copy = |from, to, snap| {
            let selection = p.select_between(from, to, snap).expect("a selection");
            p.selection_text(&selection)
        };
        assert_eq!(copy(at(0, 0, 1), at(0, 0, 2), Snap::Character), "bc");
        assert_eq!(
            copy(at(1, 0, 1), at(0, 0, 2), Snap::Character),
            "cd\nefgh\nij"
        );
        assert_eq!(copy(at(0, 1, 2), at(0, 1, 2), Snap::Line), "efgh");
        let whole = copy(at(0, 0, 0), at(1, 0, 3), Snap::Character);
        assert_eq!(format!("{whole}\n"), p.plain_text());
    }

    /// A rectangle copies the characters whose quads' centres it holds,
    /// edges included, in reading order, a line holding none contributing
    /// nothing; a rectangle with a coordinate that is not a number, or
    /// turned inside out, holds nothing.
    #[test]
    fn a_rectangle_copies_the_characters_whose_centres_it_holds() {
        let p = page(vec![
            vec![
                line("abcd", (0.0, 100.0), RIGHT),
                line("efgh", (0.0, 80.0), RIGHT),
            ],
            vec![line("ijkl", (0.0, 10.0), RIGHT)],
        ]);
        // Centres at x = 2.5, 7.5, 12.5, 17.5 and y = line + 3.
        assert_eq!(p.rectangle_text((5.0, 0.0, 15.0, 200.0)), "bc\nfg\njk");
        assert_eq!(p.rectangle_text((7.5, 83.0, 12.5, 103.0)), "bc\nfg");
        assert_eq!(p.rectangle_text((7.6, 83.0, 12.4, 103.0)), "");
        assert_eq!(p.rectangle_text((0.0, 50.0, 100.0, 200.0)), "abcd\nefgh");
        assert_eq!(p.rectangle_text((f64::NAN, 0.0, 100.0, 200.0)), "");
        assert_eq!(p.rectangle_text((15.0, 0.0, 5.0, 200.0)), "");
    }
}
