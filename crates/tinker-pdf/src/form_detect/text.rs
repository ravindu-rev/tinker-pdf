//! The characters of a page, as detection reads them: what is printed and where, the
//! lines and squares some of them draw, and the phrases the rest make
//! (`docs/design/form-detection.md`, "What characters draw" and "Labels").

use tinker_pdf_content::text::INSERTED_SPACE_GAP;
use tinker_pdf_content::{TextLine, TextPage, WritingMode};

use super::frame::{printed, Frame};
use super::ink::{middle, Line};
use super::net::{Bound, Cell};
use super::sweep::{nearest, Rect, Way};
use crate::page_objects::ideographic;
use crate::reading_order::{runs_across, InferredOrder};

/// How many dots in a row are a line to write on rather than the end of a sentence left
/// open.
const LEADER_DOTS: usize = 8;

/// The widest gap between two low lines that are one, in ems of their size.
const LOW_LINE_GAP: f64 = 0.15;

/// The widest white between two dots of a leader, in ems of their size.
const LEADER_GAP: f64 = 1.0;

/// The widest white within a phrase, in ems: an ideographic space, whose ends may be rounded.
const WITHIN: f64 = 1.01;

/// The size of the text of a page that has none, in points.
const NO_TEXT: f64 = 10.0;

/// A character that is printed.
#[derive(Clone, Copy, Debug)]
pub(super) struct Glyph {
    /// Its em box, in the frame.
    pub rect: Rect,
    /// Its font's size, in units of the page.
    pub size: f64,
    /// Whether it draws a line or a square rather than saying something.
    pub draws: bool,
}

/// A line made of characters.
#[derive(Clone, Copy, Debug)]
pub(super) struct Written {
    pub line: Line,
    /// Whether it is one character, a low line by itself.
    pub single: bool,
    /// Whether it is a row of dots.
    pub leader: bool,
}

/// The characters of a page in its frame, and what some of them draw.
#[derive(Clone, Debug, Default)]
pub(super) struct Glyphs {
    /// What is printed, in the order of the stream.
    pub printed: Vec<Glyph>,
    /// For each character of the page in that order, which of `printed` it is.
    of: Vec<Option<usize>>,
    /// The lines they draw.
    pub lines: Vec<Written>,
    /// The squares they draw.
    pub squares: Vec<Cell>,
    /// The median size of those that say something.
    pub em: f64,
}

/// How many dots a character is.
fn dots(c: char) -> usize {
    match c {
        '.' | '\u{B7}' | '\u{2024}' => 1,
        '\u{2025}' => 2,
        '\u{2026}' => 3,
        _ => 0,
    }
}

/// Whether a character is an empty square: Unicode's, or, in a face of Wingdings, the
/// ones that face has at 0x6F to 0x72 and 0xA8, which text made with it has as
/// characters for private use.
fn square(c: char, font: Option<&str>) -> bool {
    match c {
        '\u{2610}'
        | '\u{25A1}'
        | '\u{25FB}'
        | '\u{25FD}'
        | '\u{2B1C}'
        | '\u{274F}'..='\u{2752}' => true,
        '\u{F06F}'..='\u{F072}' | '\u{F0A8}' => font.is_some_and(|f| f.contains("Wingdings")),
        _ => false,
    }
}

impl Glyphs {
    /// The characters of `turned`, the page's text as it stands in `frame` before it is
    /// mirrored, whose lines ran as `modes` says before it was turned.
    pub fn of(turned: &TextPage, modes: &[WritingMode], frame: Frame, pt: f64) -> Glyphs {
        let mut out = Glyphs::default();
        let mirror = |rect: Rect| {
            if frame.mirrored {
                (-rect.2, rect.1, -rect.0, rect.3)
            } else {
                rect
            }
        };
        let lines = turned.blocks().iter().flat_map(|block| &block.lines);
        for (line, mode) in lines.zip(modes) {
            /// A character of the line that may draw something.
            struct Drawing {
                glyph: usize,
                c: char,
                /// Its origin across the line, its baseline.
                foot: f64,
            }
            let mut drawing: Vec<Drawing> = Vec::new();
            for c in &line.chars {
                if !printed(c) || !c.size.is_finite() || c.size <= 0.0 {
                    out.of.push(None);
                    continue;
                }
                let glyph = Glyph {
                    rect: mirror(c.quad.bounds()),
                    size: c.size,
                    draws: false,
                };
                let at = out.printed.len();
                out.of.push(Some(at));
                out.printed.push(glyph);
                let mut chars = c.text.chars();
                if let (Some(only), None) = (chars.next(), chars.next()) {
                    if square(only, c.font.as_deref()) {
                        out.square(at, c.origin.1, *mode);
                    }
                    drawing.push(Drawing {
                        glyph: at,
                        c: only,
                        foot: c.origin.1,
                    });
                }
            }
            // A vertical line's characters stand side by side in it, so none of them
            // joins the next in one line.
            if *mode == WritingMode::Vertical {
                continue;
            }
            let x0 = |d: &Drawing| out.printed.get(d.glyph).map_or(0.0, |g| g.rect.0);
            crate::sort::by(&mut drawing, |a, b| x0(a).total_cmp(&x0(b)));
            let mut run: Option<(Written, usize, f64)> = None;
            let mut runs: Vec<(Written, usize, Vec<usize>)> = Vec::new();
            for d in &drawing {
                let Some(glyph) = out.printed.get(d.glyph).copied() else {
                    continue;
                };
                let low_line = matches!(d.c, '_' | '\u{FF3F}');
                let count = dots(d.c);
                if !low_line && count == 0 {
                    run = None;
                    continue;
                }
                // Where a low line's ink is under the baseline, and a dot's on it.
                let (lo, hi) = if low_line {
                    (d.foot - 0.125 * glyph.size, d.foot - 0.075 * glyph.size)
                } else {
                    (d.foot, d.foot + 0.1 * glyph.size)
                };
                let gap = if low_line { LOW_LINE_GAP } else { LEADER_GAP } * glyph.size;
                let goes_on = run.as_ref().is_some_and(|(written, _, end)| {
                    written.leader != low_line && glyph.rect.0 - end <= gap
                });
                if let (true, Some((written, all, glyphs)), Some((_, _, end))) =
                    (goes_on, runs.last_mut(), run.as_mut())
                {
                    written.line.to = glyph.rect.2;
                    written.single = false;
                    *all += count;
                    glyphs.push(d.glyph);
                    *end = glyph.rect.2;
                } else {
                    let written = Written {
                        line: Line {
                            from: glyph.rect.0,
                            to: glyph.rect.2,
                            lo,
                            hi,
                        },
                        single: low_line,
                        leader: !low_line,
                    };
                    runs.push((written, count, vec![d.glyph]));
                    run = Some((written, count, glyph.rect.2));
                }
            }
            for (written, count, glyphs) in runs {
                if written.leader && count < LEADER_DOTS {
                    continue;
                }
                for at in glyphs {
                    if let Some(glyph) = out.printed.get_mut(at) {
                        glyph.draws = true;
                    }
                }
                out.lines.push(written);
            }
        }
        let mut sizes: Vec<f64> = out
            .printed
            .iter()
            .filter(|glyph| !glyph.draws)
            .map(|glyph| glyph.size)
            .collect();
        crate::sort::by(&mut sizes, f64::total_cmp);
        out.em = sizes.get(sizes.len() / 2).copied().unwrap_or(NO_TEXT * pt);
        out
    }

    /// Keeps the square glyph `at` draws, whose origin across its line is `foot`: as wide
    /// as most faces have it, five sixths of what it moves the pen on by, and in the
    /// middle of the line's capitals, or of the column where it is set in one.
    fn square(&mut self, at: usize, foot: f64, mode: WritingMode) {
        let Some(glyph) = self.printed.get_mut(at) else {
            return;
        };
        glyph.draws = true;
        let r = glyph.rect;
        let side = (r.2 - r.0).min(glyph.size) * 5.0 / 6.0;
        let x = (r.0 + r.2) / 2.0;
        let y = match mode {
            WritingMode::Horizontal => foot + 0.35 * glyph.size,
            WritingMode::Vertical => (r.1 + r.3) / 2.0,
        };
        let half = side / 2.0;
        let rect = (x - half, y - half, x + half, y + half);
        self.squares.push(Cell::plain(rect, Bound::Character));
    }
}

/// A stretch of text that stands by itself on its line.
#[derive(Clone, Debug)]
pub(super) struct Phrase {
    /// The em boxes of its characters, in the frame.
    pub rect: Rect,
    /// The size of its largest character.
    pub size: f64,
    /// What it says, in the order it is read, with one space between two words.
    pub text: String,
    /// How wide its first word is, or its first character where its script has no spaces.
    pub first: f64,
    /// The cell its characters are in.
    pub cell: Option<usize>,
}

impl Phrase {
    /// Whether it can name anything: a phrase without a letter or a digit cannot.
    pub fn names(&self) -> bool {
        self.text.chars().any(char::is_alphanumeric)
    }

    /// Whether it asks for what comes after it: it ends in a colon.
    pub fn colon(&self) -> bool {
        self.text.ends_with([':', '\u{FF1A}'])
    }

    /// Whether it ends in a question mark, of any script that has its own.
    pub fn question(&self) -> bool {
        self.text.ends_with([
            '?', '\u{FF1F}', '\u{61F}', '\u{37E}', '\u{1367}', '\u{A60F}',
        ])
    }

    /// Whether it is a number, in digits or in roman ones.
    pub fn number(&self) -> bool {
        let digits = !self.text.is_empty() && self.text.chars().all(char::is_numeric);
        digits || crate::reading_order::numeral(&self.text).is_some()
    }
}

/// The phrases of a page, in the order it is read, and the boxes of the lines that run
/// another way, which make none.
#[derive(Clone, Debug, Default)]
pub(super) struct Phrases {
    pub phrases: Vec<Phrase>,
    pub others: Vec<Rect>,
}

/// A line's glyphs in the order they stand along it, each with its place among the
/// line's characters.
struct Row<'a> {
    source: &'a TextLine,
    glyphs: Vec<(usize, usize)>,
}

impl Phrases {
    /// The phrases of `glyphs` in `order`, which was inferred over the same characters:
    /// each line cut where white wider than an em, a cell or one of `uprights` stands in
    /// it. `cells` says which cell each glyph is in, and `cell_at` which one a point is.
    pub fn of(
        order: &InferredOrder,
        glyphs: &Glyphs,
        cells: &[Option<usize>],
        uprights: &[Line],
        cell_at: impl Fn(&[(f64, f64)]) -> Vec<Option<usize>>,
    ) -> Phrases {
        let mut out = Phrases::default();
        let mut rows: Vec<Row<'_>> = Vec::new();
        let mut places = order.permutation.iter();
        let glyph = |at: usize| glyphs.printed.get(at);
        for source in order.blocks.iter().flat_map(|block| &block.lines) {
            let mut row: Vec<(usize, usize)> = Vec::new();
            for (n, at) in places.by_ref().take(source.chars.len()).enumerate() {
                if let Some(glyph) = glyphs.of.get(*at).copied().flatten() {
                    row.push((glyph, n));
                }
            }
            if !runs_across(source) {
                let rects = row.iter().filter_map(|(at, _)| glyph(*at));
                out.others.extend(union(rects.map(|glyph| glyph.rect)));
                continue;
            }
            let x0 = |at: usize| glyph(at).map_or(0.0, |g| g.rect.0);
            crate::sort::by(&mut row, |a, b| x0(a.0).total_cmp(&x0(b.0)));
            rows.push(Row {
                source,
                glyphs: row,
            });
        }

        // Where a word ends, what stands in the white after it is asked for all of them
        // together.
        let mut whites: Vec<Rect> = Vec::new();
        for row in &rows {
            let mut end = f64::NEG_INFINITY;
            for g in row.glyphs.iter().filter_map(|(at, _)| glyph(*at)) {
                if end.is_finite() && g.rect.0 - end > INSERTED_SPACE_GAP * g.size {
                    let (_, y) = middle(g.rect);
                    whites.push((end, y, g.rect.0, y));
                }
                end = end.max(g.rect.2);
            }
        }
        let middles: Vec<(f64, f64)> = whites.iter().map(|white| middle(*white)).collect();
        let within = cell_at(&middles);
        let walls: Vec<Rect> = uprights
            .iter()
            .map(|line| (line.lo, line.from, line.hi, line.to))
            .collect();
        let ends: Vec<Rect> = whites
            .iter()
            .map(|white| (white.2, white.1, white.2, white.3))
            .collect();
        let before = nearest(Way::Before, &walls, &ends, 0.0);
        let parted = whites.iter().zip(within).zip(before);
        let mut parted = parted.map(|((white, cell), wall)| {
            let wall = wall.and_then(|at| walls.get(at));
            (cell, wall.is_some_and(|wall| wall.0 >= white.0))
        });

        for row in &rows {
            let mut open: Vec<(usize, usize)> = Vec::new();
            let mut end = f64::NEG_INFINITY;
            let mut cell: Option<usize> = None;
            for (at, n) in &row.glyphs {
                let Some(g) = glyph(*at) else { continue };
                let here = cells.get(*at).copied().flatten();
                let mut cuts = g.draws || (here != cell && !open.is_empty());
                if end.is_finite() && g.rect.0 - end > INSERTED_SPACE_GAP * g.size {
                    let (between, wall) = parted.next().unwrap_or((None, false));
                    let wide = g.rect.0 - end > WITHIN * glyphs.em.max(g.size);
                    cuts |= wide || wall || between != here;
                }
                if cuts {
                    let done = std::mem::take(&mut open);
                    out.phrases.extend(phrase(row, done, cell, glyphs));
                }
                if !g.draws {
                    open.push((*at, *n));
                    cell = here;
                }
                end = end.max(g.rect.2);
            }
            out.phrases.extend(phrase(row, open, cell, glyphs));
        }
        out
    }
}

/// The phrase that `glyphs` of `row` make in `cell`, or `None` for none of them.
fn phrase(
    row: &Row<'_>,
    mut glyphs: Vec<(usize, usize)>,
    cell: Option<usize>,
    all: &Glyphs,
) -> Option<Phrase> {
    let glyph = |at: usize| all.printed.get(at);
    let rect = union(
        glyphs
            .iter()
            .filter_map(|(at, _)| glyph(*at))
            .map(|g| g.rect),
    )?;
    let mut first: Option<f64> = None;
    for (at, n) in &glyphs {
        let Some(g) = glyph(*at) else { continue };
        if first.is_some_and(|end| g.rect.0 - end > INSERTED_SPACE_GAP * g.size) {
            break;
        }
        first = Some(first.map_or(g.rect.2, |end| end.max(g.rect.2)));
        let c = row.source.chars.get(*n);
        if c.is_some_and(|c| c.text.chars().next().is_some_and(ideographic)) {
            break;
        }
    }
    crate::sort::by_key(&mut glyphs, |(_, n)| *n);
    let mut text = String::new();
    let mut size = 0.0f64;
    let mut last: Option<(Glyph, usize)> = None;
    for (at, n) in glyphs {
        let (Some(g), Some(c)) = (glyph(at), row.source.chars.get(n)) else {
            continue;
        };
        if let Some((before, m)) = last {
            let written = row.source.chars.get(m + 1..n).unwrap_or_default().iter();
            let white = (g.rect.0 - before.rect.2).max(before.rect.0 - g.rect.2);
            if white > INSERTED_SPACE_GAP * g.size.max(before.size)
                || written
                    .filter(|c| !c.text.is_empty())
                    .any(|c| c.text.trim().is_empty())
            {
                text.push(' ');
            }
        }
        text.push_str(c.text.trim());
        size = size.max(g.size);
        last = Some((*g, n));
    }
    Some(Phrase {
        rect,
        size,
        text,
        first: first.map_or(0.0, |end| end - rect.0),
        cell,
    })
}

/// The box round several.
pub(super) fn union(rects: impl Iterator<Item = Rect>) -> Option<Rect> {
    rects.reduce(|a, b| (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3)))
}
