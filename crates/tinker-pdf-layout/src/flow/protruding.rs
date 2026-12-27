//! What a line begins and ends with, a little past the edges of its column
//! ([`crate::Options::optical_margins`]).
//!
//! The edge of a column is where the eye sees the lines begin and end, which is where they are
//! dense. A mark that has little ink, or a letter whose side is hollow, leaves a notch in it
//! where it is set flush; so each is past the edge by a part of its advance, which [`shares`]
//! has: the part that `docs/design/epub-layout.md` gives its reasons for.
//!
//! A line is broken and set as if its measure were wider by that, at the side that each is on:
//! one that is flush there has its mark past the edge, one that is ragged there only where it
//! is full, and a centred one has its middle where that is of what is not past an edge.
//!
//! # Where there is nothing past an edge
//!
//! - Where something is there: a float, or in less room than that the edge of a box with a
//!   border, a background or a clip, of a box with a flow of its own such as a cell, or of the
//!   page. What is blank between the two is as much as there may be ([`Fence`]).
//! - On a line that is indented, at that side, for its beginning is no edge.
//! - On a line with text that goes the other way than its paragraph. Which of its characters
//!   are at its two ends is not known before UAX #9 has ordered it, which is the painter's.

use super::{piece_at, BorderStyle, Builder, Clip, Consumed, Piece, EPSILON, HYPHEN};
use crate::metrics::{FirstStrong, Metrics};

/// Sixteenths: of its advance what a glyph has past the edge that a line begins at, and past
/// the one that it ends at.
fn shares(ch: char) -> (u8, u8) {
    match ch {
        // A dot, at the foot of the line.
        '.' | ',' | '\u{60c}' | '\u{6d4}' => (0, 12),
        // A mark at the head of the line, and one at its foot that opens a quotation.
        '\'' | '"' | '\u{2018}' | '\u{2019}' | '\u{201b}' => (8, 8),
        '\u{201c}' | '\u{201d}' | '\u{201f}' | '\u{5f3}' | '\u{5f4}' => (8, 8),
        '\u{201a}' | '\u{201e}' => (8, 0),
        // A short stroke in the middle of it, and two dots.
        '-' | '\u{2010}' | '\u{2011}' | '\u{5be}' => (8, 8),
        ':' | ';' | '\u{b7}' | '\u{61b}' => (0, 8),
        // What is of the same kind and twice as wide or more.
        '\u{2013}' | '\u{2026}' | '\u{ab}' | '\u{bb}' | '\u{2039}' | '\u{203a}' => (4, 4),
        '\u{2014}' | '\u{2015}' => (2, 2),
        // As high as a letter, and thin or hollow.
        '(' | '[' | '{' | '\u{a1}' | '\u{bf}' => (2, 0),
        ')' | ']' | '}' | '!' | '?' | '\u{61f}' => (0, 2),
        // Full width, with half of the em blank on that side.
        '\u{3001}' | '\u{3002}' | '\u{ff0c}' | '\u{ff0e}' => (0, 8),
        '\u{3009}' | '\u{300b}' | '\u{300d}' | '\u{300f}' | '\u{3011}' | '\u{3015}' => (0, 8),
        '\u{ff09}' | '\u{ff3d}' | '\u{ff5d}' => (0, 8),
        '\u{3008}' | '\u{300a}' | '\u{300c}' | '\u{300e}' | '\u{3010}' | '\u{3014}' => (8, 0),
        '\u{ff08}' | '\u{ff3b}' | '\u{ff5b}' => (8, 0),
        // Letters that are at the edge with their head or their foot alone.
        'A' | 'T' | 'V' | 'W' | 'Y' | 'v' | 'w' | 'y' => (1, 1),
        '\u{391}' | '\u{394}' | '\u{39b}' | '\u{3a4}' | '\u{3a5}' | '\u{3bd}' => (1, 1),
        '\u{410}' | '\u{422}' | '\u{423}' | '\u{443}' => (1, 1),
        'J' => (1, 0),
        'F' | 'L' | 'P' | 'r' | '\u{393}' | '\u{413}' | '\u{433}' => (0, 1),
        _ => (0, 0),
    }
}

/// How far to either side what is on the lines of a box may be.
#[derive(Clone, Copy, Debug)]
pub(super) struct Fence {
    /// The record of the box that is as far, or nothing for the flow itself.
    block: Option<usize>,
    left: f64,
    right: f64,
}

/// The measure of a line, and how much there may be past its beginning and its end.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Room {
    pub width: f64,
    pub start: f64,
    pub end: f64,
}

impl Room {
    /// One with nothing past it.
    pub(super) fn of(width: f64) -> Room {
        Room {
            width,
            start: 0.0,
            end: 0.0,
        }
    }
}

/// The text of an inline formatting context, as [`Builder::lines`] has it.
#[derive(Clone, Copy)]
pub(super) struct Text<'t> {
    pub content: &'t str,
    pub spans: &'t [(usize, usize, usize)],
    pub pieces: &'t [Piece],
}

/// What of a context's lines may be past their edges.
#[derive(Debug, Default)]
pub(super) struct Edges {
    /// How much is blank left and right of the box that they are in, or nothing where nothing
    /// goes past an edge.
    blank: Option<(f64, f64)>,
    /// The characters that go the other way than their paragraph, by where they are.
    against: Vec<usize>,
}

/// What the end of a line has past it: how much, and which character that is of, but for a
/// hyphen which is not in the text.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Closing {
    pub by: f64,
    pub at: Option<usize>,
}

impl Edges {
    /// The measure of a line `width` wide from `x`, in a box of so much `measure` from the
    /// left edge it has there. Its beginning is no edge where it has an `indent`.
    pub(super) fn room(
        &self,
        (x, width): (f64, f64),
        (left, measure): (f64, f64),
        (indent, rtl): (f64, bool),
    ) -> Room {
        let Some(blank) = self.blank else {
            return Room::of(width);
        };
        let (before, after) = match rtl {
            true => (0.0, indent),
            false => (indent, 0.0),
        };
        // What floats there has moved the edge.
        let is_at = |edge: f64, own: f64| (edge - own).abs() <= EPSILON;
        let on_left = if is_at(x - before, left) {
            blank.0
        } else {
            0.0
        };
        let is_whole = is_at(x + width + after, left + measure);
        let on_right = if is_whole { blank.1 } else { 0.0 };
        let (start, end) = match rtl {
            true => (on_right, on_left),
            false => (on_left, on_right),
        };
        Room {
            width,
            start: if indent == 0.0 { start } else { 0.0 },
            end,
        }
    }

    /// How many of the characters before one go against their paragraph.
    pub(super) fn against(&self, at: usize) -> usize {
        self.against.partition_point(|&other| other < at)
    }

    pub(super) fn is_none(&self) -> bool {
        self.blank.is_none()
    }
}

/// What is past the edges of a line from `start` on, whose two ends have so much there.
pub(super) fn both(opening: f64, closing: Closing, start: usize, room: Room) -> (f64, f64) {
    let end = match closing.at == Some(start) {
        // One character is past one edge.
        true => 0.0,
        false => closing.by.min(room.end),
    };
    (opening.min(room.start), end)
}

impl<M: Metrics> Builder<'_, M> {
    /// Has the lines in a box, whose record is there, go no further than its padding edges:
    /// where something of it is seen there, or cuts what is past it, or where it has the
    /// flow.
    pub(super) fn fence(&mut self, block: usize, style: &Consumed) {
        if self.optical.is_none() {
            return;
        }
        let round = self.innermost();
        let is_root = self.aside > 0 && block == 0;
        let is_seen = style.background_color.a != 0
            || style.border_width.left > 0.0 && style.border_style.left != BorderStyle::None
            || style.border_width.right > 0.0 && style.border_style.right != BorderStyle::None;
        let is_cut = Clip::of(style, false).any();
        let Some(record) = self.flow.blocks.get(block) else {
            return;
        };
        let has_image = style
            .paint
            .as_ref()
            .is_some_and(|paint| paint.image.is_some());
        if is_root || is_seen || is_cut || has_image {
            let left = record.x + record.border_width.left;
            let right = record.x + record.width - record.border_width.right;
            self.fences.push(Fence {
                block: Some(block),
                left: left.max(round.left),
                right: right.min(round.right),
            });
        }
    }

    /// Has the lines of a column `width` wide go so far `into` the gap on either side of it.
    pub(super) fn fence_column(&mut self, width: f64, into: f64) {
        if self.optical.is_some() {
            self.fences.push(Fence {
                block: None,
                left: -into,
                right: width + into,
            });
        }
    }

    /// How far the lines may go that are met next.
    fn innermost(&mut self) -> Fence {
        while let Some(fence) = self.fences.last() {
            let is_open = |block: usize| self.open.binary_search(&block).is_ok();
            if fence.block.is_none_or(is_open) {
                return *fence;
            }
            self.fences.pop();
        }
        let margin = match self.aside {
            0 => self.optical.unwrap_or_default(),
            _ => 0.0,
        };
        Fence {
            block: None,
            left: -margin,
            right: self.page.0 + margin,
        }
    }

    /// What may be past the edges of the lines in a box `width` wide from `x` on. A trial asks
    /// how wide its text is and has nothing there.
    pub(super) fn edges(&mut self, (x, width): (f64, f64)) -> Edges {
        let mut edges = Edges::default();
        if self.optical.is_some() && self.measured.is_none() {
            let fence = self.innermost();
            let left = (x - fence.left).max(0.0);
            edges.blank = Some((left, (fence.right - x - width).max(0.0)));
        }
        edges
    }

    /// Begins a paragraph of the text, from `start` to `end`: finds what goes against it.
    pub(super) fn begin_edges(
        &self,
        edges: &mut Edges,
        text: Text<'_>,
        (start, end): (usize, usize),
        rtl: bool,
    ) {
        if edges.is_none() {
            return;
        }
        edges.against.clear();
        let first = text.spans.partition_point(|&(_, to, _)| to <= start);
        for &(from, to, piece) in text.spans.get(first..).unwrap_or_default() {
            if from >= end {
                break;
            }
            let from = from.max(start);
            let slice = text.content.get(from..to.min(end)).unwrap_or_default();
            let piece = text.pieces.get(piece);
            let is_turned = piece.is_some_and(|piece| !piece.embeddings.is_empty());
            for (at, ch) in slice.char_indices() {
                if is_turned || self.goes_against(ch, rtl) {
                    edges.against.push(from + at);
                }
            }
        }
    }

    /// Whether a character is a strong one of the other direction.
    fn goes_against(&self, ch: char, rtl: bool) -> bool {
        // No character before these is of the right-to-left scripts.
        if !rtl && ch < '\u{590}' {
            return false;
        }
        let strong = self.metrics.first_strong(ch.encode_utf8(&mut [0; 4]));
        match strong {
            Some(FirstStrong::Left) => rtl,
            Some(FirstStrong::Right) => !rtl,
            _ => false,
        }
    }

    /// How much of the character that a line begins with is past its edge.
    pub(super) fn opening(&self, edges: &Edges, text: Text<'_>, start: usize) -> f64 {
        if edges.is_none() {
            return 0.0;
        }
        let first = text
            .content
            .get(start..)
            .and_then(|rest| rest.chars().next());
        first.map_or(0.0, |ch| self.part_of(text, start, ch, shares(ch).0))
    }

    /// How much of the character that a line from `start` to `end` ends with is past its edge,
    /// which is a hyphen's where the break puts one there.
    pub(super) fn closing(
        &self,
        edges: &Edges,
        text: Text<'_>,
        (start, end): (usize, usize),
        is_hyphenated: bool,
    ) -> Closing {
        if edges.is_none() {
            return Closing::default();
        }
        let line = text.content.get(start..end).unwrap_or_default();
        let seen = line.trim_end_matches([' ', '\n']);
        let Some((at, ch)) = seen.char_indices().next_back() else {
            return Closing::default();
        };
        let at = start + at;
        match is_hyphenated {
            true => Closing {
                by: self.part_of(text, at, HYPHEN, shares(HYPHEN).1),
                at: None,
            },
            false => Closing {
                by: self.part_of(text, at, ch, shares(ch).1),
                at: Some(at),
            },
        }
    }

    /// So many sixteenths of the advance of a character, in the style that the text has
    /// `at` a place.
    fn part_of(&self, text: Text<'_>, at: usize, ch: char, sixteenths: u8) -> f64 {
        let piece = piece_at(text.spans, at).and_then(|piece| text.pieces.get(piece));
        let Some(piece) = piece.filter(|_| sixteenths > 0) else {
            return 0.0;
        };
        let advance = self.advance_of(ch.encode_utf8(&mut [0; 4]), &piece.style.font());
        advance * f64::from(sixteenths) / 16.0
    }

    /// What is past the two edges of a line from `start` to `end`.
    pub(super) fn past_edges(
        &self,
        edges: &Edges,
        text: Text<'_>,
        (start, end): (usize, usize),
        is_hyphenated: bool,
        room: Room,
    ) -> (f64, f64) {
        if edges.is_none() || edges.against(start) < edges.against(end) {
            return (0.0, 0.0);
        }
        let closing = self.closing(edges, text, (start, end), is_hyphenated);
        both(self.opening(edges, text, start), closing, start, room)
    }
}

/// Where a line's left edge is and how wide it is, with so much past its beginning and its end.
pub(super) fn widened((x, width): (f64, f64), (start, end): (f64, f64), rtl: bool) -> (f64, f64) {
    let on_left = if rtl { end } else { start };
    (x - on_left, width + start + end)
}
