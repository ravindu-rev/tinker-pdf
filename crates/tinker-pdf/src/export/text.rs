//! The characters of a document's pages put together as the text of blocks.
//!
//! # Pieces
//!
//! A page is read once and let go. What the export keeps of it is its lines
//! cut into **pieces** ([`Piece`]): a run of characters with no white space in
//! it, on one line and set alike, that one part of the document holds. A piece ends too
//! wherever a sentence may (UAX #29), so every sentence of a block, whatever
//! its pieces make when they are put together, is a whole number of them, and
//! where a sentence is drawn is known to the character
//! ([`crate::export::Provenance::boxes`]).
//!
//! # Joining them
//!
//! Two pieces of one line are one word where that line has nothing between
//! them, and two where its characters are set apart, by white space drawn or by
//! a gap ([`Spaced`]). From one line to the next, an exponent or the mark of a
//! note, for which the page has a line cut in two, stands against its word
//! ([`abut`]), a dropped initial is the first letter of the word beside its top
//! ([`Joined::is_initial`]), a word a hyphen cuts is one word without it
//! ([`hyphen_join`]), one a line's end cuts at its own hyphen or at a dash keeps it,
//! two characters of a script that sets no spaces stand side by side, and anything
//! else has a space between ([`Composer`]).
//!
//! # What stands on what
//!
//! A text an element states for what it draws (14.9.4) is cut into pieces of
//! its own, each drawn where the glyphs it stands for are. A formula is one
//! object of the text, U+FFFC to whoever reads the sentences, written where the
//! line of text it stands in has it. All that its element holds is read in it
//! and in no other place: the characters it is drawn with, the white space
//! between them, and the texts stated for it and in it, as for a letter whose
//! glyph is an italic one of mathematics or an operator that draws nothing.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::sync::Arc;

use tinker_pdf_content::text::INSERTED_SPACE_GAP;
use tinker_pdf_content::words::{ends_sentence, oriented_union};
use tinker_pdf_content::{hyphen_join, sentence_boundaries, CharFlags, Quad, TextChar, TextLine};

use super::classify::{tenths, Letters};
use super::links::Links;
use super::marks::{self, Marks};
use super::{
    ExportBlock, ExportBox, ExportFormula, ExportImage, ExportWarning, Inline, Provenance,
};
use crate::compare::read::{no_space_between, Line, Spaced};
use crate::math::{MathSource, MathZone};
use crate::structure::{Place, StatedElement};
use crate::Page;

/// What stands for an image or a formula in a block's plain text (U+FFFC
/// OBJECT REPLACEMENT CHARACTER).
pub(super) const OBJECT: char = '\u{FFFC}';

/// How tall a letter is that stands over more rows than one, as a share of the size
/// of those.
pub(super) const DROPPED: f64 = 1.5;

/// Where a piece begins or ends on the line it is read on: the line's number,
/// and how many times that line sets its characters apart before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stand {
    line: u32,
    gap: u32,
}

/// Where characters are drawn: on one line, beside each other.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Mark {
    /// The line's number, which no other line of any page has.
    line: u32,
    /// The first and the last of them among the line's characters as they
    /// stand along it, white space aside.
    first: u32,
    last: u32,
    quad: Quad,
}

/// How characters are set.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Style {
    /// Their size, in tenths of a point.
    size: u32,
    /// Their face, in [`Drawn::faces`].
    face: Option<u32>,
    /// What how they are drawn marks them with: bold is strong, an italic is
    /// emphasis, and the link they are of is the one drawn round them.
    marks: Marks,
    /// The language they are in, in [`Drawn::languages`].
    language: Option<u32>,
}

/// A run of characters a sentence is cut before or after and never inside.
#[derive(Clone, Debug)]
pub(crate) struct Piece {
    /// Where its text is in [`Drawn::text`].
    text: Range<usize>,
    style: Style,
    from: Stand,
    to: Stand,
    /// For a piece of a text that is stated: whether the text has white space
    /// before it, but at its first where it has none, which where it stands
    /// says.
    inner: Option<bool>,
    /// Where it is drawn, in [`Drawn::marks`].
    marks: Range<usize>,
    /// The page's block of lines it is in, by a number no other has.
    pub(crate) block: u32,
    /// The formula it is part of, in [`Drawn::formulas`].
    pub(super) zone: Option<usize>,
}

/// A part of what a sequence of marked content draws, or a block of a page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Atom {
    /// A piece, in [`Drawn::pieces`].
    Piece(usize),
    /// A drawing of an image, in [`Drawn::images`].
    Image(usize),
}

/// The drawing of an image a page's content makes.
#[derive(Clone, Copy, Debug)]
pub(crate) struct DrawnImage {
    pub(crate) at: super::ImagePlacement,
    line: u32,
    quad: Quad,
    /// The link that is round it, by the number of where that goes ([`Links::goes`]).
    pub(crate) link: Option<u32>,
}

/// A formula with a reading, on a page.
#[derive(Clone, Debug)]
pub(crate) struct DrawnFormula {
    pub(crate) formula: ExportFormula,
    line: u32,
    /// Where it starts and where it ends on the line of text it is written in.
    from: Stand,
    to: Stand,
    /// How many pieces it is made of, one that no place was found for among
    /// them.
    pieces: usize,
    /// Whether a place was found for any.
    placed: bool,
}

/// What a line has of a formula: how many characters, and the first and the last
/// gap of the line they stand after.
#[derive(Clone, Copy, Debug)]
struct Share {
    letters: usize,
    from: u32,
    to: u32,
}

/// What an element's stated text stands on (14.9.4).
#[derive(Default)]
struct Replaced {
    glyphs: Vec<(TextChar, usize)>,
    /// Where each of `glyphs` stands and is drawn.
    at: Vec<(Stand, Mark)>,
    block: u32,
    /// How the first of them is set.
    style: Style,
}

/// The pages of a document as far as they were read.
#[derive(Default)]
pub(crate) struct Drawn {
    text: String,
    pub(crate) pieces: Vec<Piece>,
    marks: Vec<Mark>,
    /// The page of each line, by its number.
    lines: Vec<u32>,
    pub(crate) formulas: Vec<DrawnFormula>,
    /// Those the structure tree states, by their page and the number the tree's
    /// walk gave them ([`Place::formula`]).
    elements: BTreeMap<(u32, u32), usize>,
    pub(crate) images: Vec<DrawnImage>,
    /// What the pages draw at each place, in the pages' order: a place of the
    /// structure tree's walk ([`crate::structure::Places`]), or a block of a
    /// page.
    pub(crate) at: BTreeMap<u32, Vec<Atom>>,
    /// The characters each stated text replaces, by its number.
    replaced: BTreeMap<u32, Replaced>,
    /// How many blocks of lines were read.
    blocks: u32,
    /// The names of the faces the text is set in, each as `/BaseFont` has it,
    /// and the number each is known by.
    faces: Vec<Arc<str>>,
    face_numbers: BTreeMap<Arc<str>, u32>,
    /// Which of those of the page read last lean.
    leaning: marks::Faces,
    /// The languages the text is in, each as the document writes it, and the number each
    /// is known by.
    languages: Vec<Arc<str>>,
    language_numbers: BTreeMap<Arc<str>, u32>,
    pub(crate) links: Links,
}

/// A word of a row of text, or what stands in the row as one: an image or a
/// formula, whose text is [`OBJECT`].
pub(super) struct Word<'d> {
    pub(super) text: String,
    /// Where it starts and where it ends along the row.
    pub(super) from: f64,
    pub(super) to: f64,
    /// The face its first character is set in, or nothing where none is named.
    pub(super) face: &'d str,
    /// How many of the row's atoms it is made of.
    pub(super) atoms: usize,
}

/// A page's lines as they are read into a [`Drawn`].
pub(super) struct Reader<'d> {
    drawn: &'d mut Drawn,
    page: u32,
    /// The formula each glyph of the page is part of, by the glyph's place
    /// among the page's.
    zones: BTreeMap<u32, usize>,
    /// How many characters of no formula each line of the page has, and what
    /// each has of a formula.
    prose: BTreeMap<u32, usize>,
    shares: BTreeMap<(usize, u32), Share>,
    /// The face of the last character read, whether that is an italic, and whether
    /// the character is slanted.
    face: Option<u32>,
    leans: bool,
    slanted: bool,
    /// The language of the last character that is in any.
    language: Option<u32>,
    read: Counted,
}

/// The characters of a page that were read, white space aside.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Counted {
    /// How many a place was found for.
    pub(super) placed: usize,
    /// How many none was.
    pub(super) nowhere: usize,
}

impl Drawn {
    /// Nothing read yet, of a document with `links`.
    pub(super) fn with(links: Links) -> Drawn {
        Drawn {
            links,
            ..Drawn::default()
        }
    }

    /// Turns to `page`: what is read next is what it draws.
    pub(super) fn turn(&mut self, page: &Page) {
        self.leaning.of(page);
        self.links.turn(page);
    }

    /// Reads the page turned to, of which `zones` are the formulas with a reading
    /// and their glyphs.
    pub(super) fn page(&mut self, page: u32, zones: Vec<(MathZone, Vec<u32>)>) -> Reader<'_> {
        let mut of = BTreeMap::new();
        for (zone, glyphs) in zones {
            let line = self.line_alone(page);
            let number = self.formulas.len();
            of.extend(glyphs.into_iter().map(|glyph| (glyph, number)));
            let alone = Stand { line, gap: 0 };
            self.formulas.push(DrawnFormula {
                formula: ExportFormula { page, zone },
                line,
                from: alone,
                to: alone,
                pieces: 0,
                placed: false,
            });
        }
        Reader {
            page,
            drawn: self,
            zones: of,
            prose: BTreeMap::new(),
            shares: BTreeMap::new(),
            face: None,
            leans: false,
            slanted: false,
            language: None,
            read: Counted::default(),
        }
    }

    /// The number of a line of its own on `page`, for what stands on no line
    /// of text.
    fn line_alone(&mut self, page: u32) -> u32 {
        let number = u32::try_from(self.lines.len()).unwrap_or(u32::MAX);
        self.lines.push(page);
        number
    }

    fn page_of(&self, line: u32) -> Option<u32> {
        self.lines.get(line as usize).copied()
    }

    /// `mark` as where a part of the sentence `sentence` is drawn, where it is
    /// drawn anywhere.
    fn stretch(&self, sentence: u32, mark: &Mark) -> Option<Stretch> {
        Some(Stretch {
            sentence,
            page: self.page_of(mark.line)?,
            line: mark.line,
            first: mark.first,
            last: mark.last,
            quad: Some(mark.quad).filter(Quad::is_finite)?,
        })
    }

    /// Adds a piece whose text is `text`, drawn as `marks` say.
    fn push(
        &mut self,
        text: &str,
        marks: &[Mark],
        piece: impl FnOnce(Range<usize>, Range<usize>) -> Piece,
    ) -> Atom {
        let (start, first) = (self.text.len(), self.marks.len());
        self.text.push_str(text);
        self.marks.extend_from_slice(marks);
        let piece = piece(start..self.text.len(), first..self.marks.len());
        self.pieces.push(piece);
        Atom::Piece(self.pieces.len() - 1)
    }

    /// Reads the texts elements state, once every page of `read` is: `stated`
    /// are all the document's, in the order the structure tree's walk meets
    /// them. One that stands for nothing these pages draw, on a page that is
    /// none of them, says nothing here.
    pub(super) fn state(&mut self, stated: &[StatedElement], read: &Range<u32>) {
        let mut replaced = std::mem::take(&mut self.replaced);
        for (number, element) in (0u32..).zip(stated) {
            let mut held = replaced.remove(&number).unwrap_or_default();
            if held.at.is_empty() {
                // Nothing it stands for is drawn as a character.
                let Some(page) = element.page.filter(|page| read.contains(page)) else {
                    continue;
                };
                let line = self.line_alone(page);
                held.block = self.next_block();
                held.at.push((Stand { line, gap: 0 }, Mark::nowhere(line)));
            }
            let page = held.at.first().and_then(|(at, _)| self.page_of(at.line));
            let zone = page.zip(element.formula);
            let zone = zone.and_then(|at| self.elements.get(&at).copied());
            let read = Spaced::over(&element.text, held.glyphs.iter().map(|(c, _)| c));
            let atoms = self.stated_pieces(&read, &held, zone);
            if let Some(formula) = zone.and_then(|at| self.formulas.get_mut(at)) {
                formula.pieces += atoms.len();
                formula.placed |= !atoms.is_empty();
            }
            self.at.entry(element.at).or_default().extend(atoms);
        }
    }

    /// The pieces of the stated text `read`, each drawn where the glyphs that
    /// stand for it are, `zone` being the formula it is a part of.
    fn stated_pieces(&mut self, read: &Spaced, held: &Replaced, zone: Option<usize>) -> Vec<Atom> {
        let mut out: Vec<Atom> = Vec::new();
        let (Some(first), Some(last)) = (held.at.first(), held.at.last()) else {
            return out;
        };
        // White space at either end of it is the text's own, as what is
        // between two pieces of it is.
        let (from, mut to) = (first.0, last.0);
        let ends_apart = read.text.ends_with(' ');
        // The first glyph that ends past the piece's start, and one past the
        // last that starts before its end.
        let (mut glyph, mut past) = (0usize, 0usize);
        for (range, space) in pieces_of(&read.text) {
            while read
                .spans
                .get(glyph)
                .is_some_and(|span| span.end <= range.start)
            {
                glyph += 1;
            }
            past = past.max(glyph);
            while read
                .spans
                .get(past)
                .is_some_and(|span| span.start < range.end)
            {
                past += 1;
            }
            let drawn = held.at.get(glyph..past).unwrap_or_default();
            let mut marks: Vec<Mark> = drawn
                .chunk_by(|a, b| a.1.line == b.1.line)
                .filter_map(|part| Mark::round(part.iter().map(|(_, mark)| *mark)))
                .collect();
            if marks.is_empty() {
                marks.push(Mark::nowhere(first.1.line));
            }
            let inner = (space || !out.is_empty()).then_some(space);
            if ends_apart
                && read
                    .text
                    .get(range.end..)
                    .is_some_and(|t| t.trim().is_empty())
            {
                to.gap = u32::MAX;
            }
            let text = read.text.get(range).unwrap_or_default().to_string();
            out.push(self.push(&text, &marks, |text, marks| Piece {
                text,
                style: held.style,
                from,
                to,
                inner,
                marks,
                block: held.block,
                zone,
            }));
        }
        out
    }

    fn next_block(&mut self) -> u32 {
        let number = self.blocks;
        self.blocks = self.blocks.saturating_add(1);
        number
    }

    /// The box of the drawing of an image `at`, whose placement carries the
    /// unit square through `matrix` (8.9.5.2).
    pub(super) fn image(&mut self, at: super::ImagePlacement, matrix: [f64; 6]) -> usize {
        let [a, b, c, d, e, f] = matrix;
        let corner = |x: f64, y: f64| (a * x + c * y + e, b * x + d * y + f);
        let line = self.line_alone(at.page);
        let quad = Quad {
            ul: corner(0.0, 1.0),
            ur: corner(1.0, 1.0),
            ll: corner(0.0, 0.0),
            lr: corner(1.0, 0.0),
        };
        let link = self.links.round_image(&quad);
        self.images.push(DrawnImage {
            at,
            line,
            quad,
            link,
        });
        self.images.len() - 1
    }

    fn text_of(&self, piece: &Piece) -> &str {
        self.text.get(piece.text.clone()).unwrap_or_default()
    }

    /// How many characters the piece `at` has.
    pub(super) fn letters(&self, at: usize) -> usize {
        let piece = self.pieces.get(at);
        piece.map_or(0, |piece| self.text_of(piece).chars().count())
    }

    /// The page that the piece `at` is drawn on.
    pub(crate) fn page_of_piece(&self, at: usize) -> Option<u32> {
        self.page_of(self.line_of_piece(at)?)
    }

    /// The line that the piece `at` starts on, by a number no other line of any page has.
    pub(crate) fn line_of_piece(&self, at: usize) -> Option<u32> {
        self.pieces.get(at).map(|piece| piece.from.line)
    }

    /// The language that the piece `at` is in, as the document writes it (14.9.2).
    pub(crate) fn language_of(&self, at: usize) -> Option<&Arc<str>> {
        let language = self.pieces.get(at)?.style.language?;
        self.languages.get(language as usize)
    }

    /// The link that is drawn round the piece `at`, by the number of where it goes.
    pub(crate) fn link_of(&self, at: usize) -> Option<u32> {
        self.drawn_as(at).link
    }

    /// All the characters of the pages, one after another.
    pub(crate) fn characters(&self) -> &str {
        &self.text
    }

    /// The formula the piece `at` is part of, in [`Drawn::formulas`], and whether
    /// it stands on the line of text that is written in.
    pub(crate) fn formula_of(&self, at: usize) -> Option<(usize, bool)> {
        let piece = self.pieces.get(at)?;
        let number = piece.zone?;
        let formula = self.formulas.get(number)?;
        Some((number, formula.from.line == piece.from.line))
    }

    /// What the piece `at` is marked with by how it is drawn.
    pub(super) fn drawn_as(&self, at: usize) -> Marks {
        let piece = self.pieces.get(at);
        piece.map_or(Marks::default(), |piece| piece.style.marks)
    }

    /// How the text of `atoms` is set, but for what is of a formula.
    pub(super) fn set(&self, atoms: &[Atom]) -> Letters {
        let mut out = Letters::default();
        for atom in atoms {
            let Atom::Piece(at) = atom else { continue };
            let piece = self.pieces.get(*at).filter(|piece| piece.zone.is_none());
            if let Some(piece) = piece {
                let style = &piece.style;
                out.count(self.text_of(piece), style.size, style.marks.strong);
            }
        }
        out
    }

    /// The words of `atoms`, a row that runs `along`, in the order it is read: cut
    /// where its lines set characters apart, and where two of them stand apart.
    pub(super) fn words(&self, atoms: &[Atom], along: (f64, f64)) -> Vec<Word<'_>> {
        let mut out: Vec<Word> = Vec::new();
        // The last piece, and where it is drawn.
        let mut last: Option<(&Piece, Option<Quad>)> = None;
        for atom in atoms {
            let (piece, quad) = match atom {
                Atom::Image(at) => (None, self.images.get(*at).map(|image| image.quad)),
                Atom::Piece(at) => {
                    let piece = self.pieces.get(*at);
                    let marks = piece.and_then(|piece| self.marks.get(piece.marks.clone()));
                    (
                        piece,
                        marks.and_then(|marks| marks.first()).map(|mark| mark.quad),
                    )
                }
            };
            let text = match piece.filter(|piece| piece.zone.is_none()) {
                Some(piece) => self.text_of(piece),
                None => "\u{FFFC}",
            };
            let goes_on = last
                .take()
                .zip(piece)
                .is_some_and(|((last, before), piece)| {
                    let one_line = last.to.line == piece.from.line;
                    let abuts = || before.zip(quad).is_some_and(|(a, b)| abut(&a, &b));
                    match (last.zone, piece.zone) {
                        (Some(a), Some(b)) if a == b => true,
                        _ if one_line => last.to.gap == piece.from.gap && piece.inner != Some(true),
                        _ => abuts(),
                    }
                });
            last = piece.map(|piece| (piece, quad));
            let own = quad
                .filter(Quad::is_finite)
                .map(|quad| extent(&quad, along));
            match out.last_mut().filter(|_| goes_on) {
                Some(word) => {
                    if !(text == "\u{FFFC}" && word.text.ends_with(OBJECT)) {
                        word.text.push_str(text);
                    }
                    word.atoms += 1;
                    if let Some((from, to)) = own {
                        (word.from, word.to) = (word.from.min(from), word.to.max(to));
                    }
                }
                None => {
                    let face = piece.and_then(|piece| self.faces.get(piece.style.face? as usize));
                    let here = out.last().map_or(0.0, |word| word.to);
                    let (from, to) = own.unwrap_or((here, here));
                    out.push(Word {
                        text: text.to_string(),
                        from,
                        to,
                        face: face.map_or("", |face| face),
                        atoms: 1,
                    });
                }
            }
        }
        out
    }

    /// What names each formula that the text has characters of and that is none
    /// of `written`: a part of it another block has, or none does, and so it is
    /// its characters.
    pub(super) fn unwritten<'a>(
        &'a self,
        written: &'a BTreeSet<usize>,
    ) -> impl Iterator<Item = ExportWarning> + 'a {
        let formulas = self.formulas.iter().enumerate();
        let left = formulas.filter(|(at, drawn)| drawn.placed && !written.contains(at));
        left.map(|(_, drawn)| ExportWarning::FormulaUnread {
            page: drawn.formula.page,
        })
    }

    /// The rectangle round where `atom` is drawn, where it is drawn anywhere.
    pub(crate) fn bounds(&self, atom: Atom) -> Option<(f64, f64, f64, f64)> {
        let quad = match atom {
            Atom::Image(at) => self.images.get(at).map(|image| image.quad),
            Atom::Piece(at) => {
                let marks = self.pieces.get(at).map(|piece| piece.marks.clone());
                let marks = marks.and_then(|marks| self.marks.get(marks));
                oriented_union(marks.unwrap_or_default().iter().map(|mark| mark.quad))
            }
        };
        quad.filter(Quad::is_finite).map(|quad| quad.bounds())
    }
}

impl Mark {
    /// The mark of what stands at `quad` alone on `line`.
    fn alone(line: u32, quad: Quad) -> Mark {
        Mark {
            line,
            first: 0,
            last: 0,
            quad,
        }
    }

    /// The mark of what is on `line` and is drawn nowhere.
    fn nowhere(line: u32) -> Mark {
        let none = (f64::NAN, f64::NAN);
        let quad = Quad {
            ul: none,
            ur: none,
            ll: none,
            lr: none,
        };
        Mark::alone(line, quad)
    }

    /// The one mark round `marks`, which are on one line.
    fn round(marks: impl Iterator<Item = Mark> + Clone) -> Option<Mark> {
        let quad = oriented_union(marks.clone().map(|mark| mark.quad))?;
        marks
            .reduce(|a, b| Mark {
                first: a.first.min(b.first),
                last: a.last.max(b.last),
                ..a
            })
            .map(|mark| Mark { quad, ..mark })
    }
}

/// `text`, whose white space is all U+0020, as pieces: each run of other
/// characters, cut wherever a sentence may end, with whether white space is
/// before it.
fn pieces_of(text: &str) -> Vec<(Range<usize>, bool)> {
    let mut out: Vec<(Range<usize>, bool)> = Vec::new();
    let (mut space, mut ends) = (false, false);
    for (at, c) in text.char_indices() {
        if c == ' ' {
            (space, ends) = (true, true);
            continue;
        }
        let end = at + c.len_utf8();
        let says = ends_sentence(c);
        let cut = std::mem::take(&mut space);
        match out.last_mut().filter(|_| !cut && !(ends && says.is_some())) {
            Some((range, _)) => range.end = end,
            None => out.push((at..end, cut)),
        }
        ends = says.unwrap_or(ends);
    }
    out
}

/// Whether `text` ends in a hyphen or a dash with no space before it, which a
/// line is broken after with none there either.
fn ends_in_a_dash(text: &str) -> bool {
    let mut letters = text.chars().rev();
    let dash = letters
        .next()
        .is_some_and(|c| matches!(c, '-' | '\u{58A}' | '\u{5BE}' | '\u{2010}'..='\u{2015}'));
    dash && letters.next().is_some_and(|c| !c.is_whitespace())
}

/// Whether `a` and `b` stand on one row, sharing half the height of the lower of
/// them or more, and one starts where the other ends, along the line `a` is on,
/// with less than a word space between.
fn abut(a: &Quad, b: &Quad) -> bool {
    let (dx, dy) = (a.lr.0 - a.ll.0, a.lr.1 - a.ll.1);
    let length = (dx * dx + dy * dy).sqrt();
    if !(length > 0.0 && a.is_finite() && b.is_finite()) {
        return false;
    }
    let (dx, dy) = (dx / length, dy / length);
    let (along, up) = ((dx, dy), (-dy, dx));
    let (a_up, b_up) = (extent(a, up), extent(b, up));
    let low = (a_up.1 - a_up.0).min(b_up.1 - b_up.0);
    let shared = a_up.1.min(b_up.1) - a_up.0.max(b_up.0);
    let (a, b) = (extent(a, along), extent(b, along));
    let gap = (b.0 - a.1).max(a.0 - b.1);
    low > 0.0 && shared >= low / 2.0 && gap.abs() <= INSERTED_SPACE_GAP * low
}

/// Where `quad` starts and where it ends the way `(x, y)`, which is one long.
fn extent(quad: &Quad, (x, y): (f64, f64)) -> (f64, f64) {
    let along = [quad.ll, quad.lr, quad.ul, quad.ur].map(|at| at.0 * x + at.1 * y);
    let least = along.into_iter().fold(f64::INFINITY, f64::min);
    (least, along.into_iter().fold(f64::NEG_INFINITY, f64::max))
}

/// Whether `c` is white space that any amount of is one space: a space, a tab
/// or a line's end. A space of a width of its own, or one no line is broken
/// at, is a character of the text.
pub(super) fn collapses(c: char) -> bool {
    matches!(c, ' ' | '\t'..='\r' | '\u{85}' | '\u{2028}' | '\u{2029}')
}

impl Reader<'_> {
    /// Learns which formula each element that states one is read as, from where
    /// `place` has the characters of the page, `chars`, that draw them.
    pub(super) fn match_formulas<'c>(
        &mut self,
        chars: impl Iterator<Item = &'c TextChar>,
        place: impl Fn(&TextChar) -> Option<Place>,
    ) {
        if self.zones.is_empty() {
            return;
        }
        for c in chars {
            let number = c.glyph.and_then(|glyph| self.zones.get(&glyph).copied());
            let zone = number.and_then(|at| self.drawn.formulas.get(at));
            if zone.is_none_or(|drawn| drawn.formula.zone.source != MathSource::Stated) {
                continue;
            }
            let element = place(c).and_then(|place| place.formula);
            if let Some((element, number)) = element.zip(number) {
                let element = self.drawn.elements.entry((self.page, element));
                element.or_insert(number);
            }
        }
    }

    /// The formula each of `chars`, a line's, is part of, `claims` being where the
    /// document has each: nothing on a page with none.
    ///
    /// What the element of a formula holds is that one's. A text stated for
    /// anything else is read in the place of what it replaces (14.9.4), a formula
    /// among it. Any other character is of the formula it draws, and white space,
    /// which no formula counts among its characters, of the one it is in: where the
    /// characters before it and after it on the line are both of that.
    fn formulas_of(&self, chars: &[TextChar], claims: &[Option<Place>]) -> Vec<Option<usize>> {
        if self.zones.is_empty() {
            return Vec::new();
        }
        let of = |(c, claim): (&TextChar, &Option<Place>)| {
            let element = claim.and_then(|claim| claim.formula);
            let element = element.and_then(|at| self.drawn.elements.get(&(self.page, at)));
            let replaced = claim.is_some_and(|claim| claim.stated.is_some());
            let glyph = c.glyph.filter(|_| !replaced);
            element.or_else(|| self.zones.get(&glyph?)).copied()
        };
        let mut out: Vec<Option<usize>> = chars.iter().zip(claims).map(of).collect();
        // The formula of the last character that is none of white space, and what
        // comes after it.
        let mut last: Option<(usize, usize)> = None;
        for (at, c) in chars.iter().enumerate() {
            if c.text.trim().is_empty() {
                continue;
            }
            let zone = out.get(at).copied().flatten();
            if let Some((_, after)) = last.filter(|(before, _)| Some(*before) == zone) {
                if let Some(between) = out.get_mut(after..at) {
                    between.fill(zone);
                }
            }
            last = zone.map(|zone| (zone, at + 1));
        }
        out
    }

    /// Begins a block of the page's lines, and gives its number.
    pub(super) fn block(&mut self) -> u32 {
        self.drawn.next_block()
    }

    /// Cuts `line`, of the block `block`, into pieces, and puts each at the
    /// place `place` gives its characters.
    pub(super) fn line(
        &mut self,
        block: u32,
        line: &TextLine,
        place: &mut dyn FnMut(&TextChar) -> Option<Place>,
    ) {
        let frame = Line::of(self.page, line);
        let on = frame.on_lines(&line.chars);
        let first = u32::try_from(self.drawn.lines.len()).unwrap_or(u32::MAX);
        let count = on.iter().max().map_or(1, |last| last + 1);
        self.drawn
            .lines
            .extend(std::iter::repeat_n(self.page, count));
        let ranks = ranks(line, &on, &frame);
        let read = Spaced::of(&line.chars, &frame);
        let claims: Vec<Option<Place>> = line.chars.iter().map(place).collect();
        let zones = self.formulas_of(&line.chars, &claims);

        // How many gaps the line has so far, whether it is at one, and whether
        // a sentence may end where it is.
        let mut gap = 0u32;
        let (mut apart, mut ends) = (false, false);
        let mut seen = 0usize;
        let mut open: Option<Open> = None;
        self.slanted = false;
        for (at, (c, span)) in line.chars.iter().zip(&read.spans).enumerate() {
            let put_in = read
                .text
                .get(seen..span.start)
                .is_some_and(|t| !t.is_empty());
            seen = span.end;
            if put_in && !apart {
                (gap, apart, ends) = (gap + 1, true, true);
            }
            let claim = claims.get(at).copied().flatten();
            let mut style = self.style(c);
            // White space by itself is nothing a link is round.
            let says = claim.is_some_and(|claim| match c.text.as_str() {
                "" => claim.stated.is_some(),
                text => text.chars().any(|c| !collapses(c)),
            });
            if says {
                style.marks.link = self.drawn.links.round(&c.quad);
            }
            let on = u32::try_from(on.get(at).copied().unwrap_or(0)).unwrap_or(u32::MAX);
            let rank = ranks.get(at).copied().unwrap_or(0);
            let mark = Mark {
                line: first.saturating_add(on),
                first: rank,
                last: rank,
                quad: c.quad,
            };
            if c.text.is_empty() {
                if let Some(number) = claim.and_then(|claim| claim.stated) {
                    let held = self.replaced(number, block, style);
                    held.glyphs.push((c.clone(), 0));
                    held.at.push((Stand { line: first, gap }, mark));
                }
                continue;
            }
            let zone = zones.get(at).copied().flatten();
            for letter in c.text.chars() {
                if collapses(letter) {
                    if !apart {
                        (gap, apart, ends) = (gap + 1, true, true);
                    }
                    continue;
                }
                let stand = Stand { line: first, gap };
                let says = ends_sentence(letter);
                let cut = std::mem::take(&mut apart) || (ends && says.is_some());
                ends = says.unwrap_or(ends);
                let Some(claim) = claim else {
                    self.read.nowhere += 1;
                    self.shut(&mut open, block);
                    if let Some(formula) = zone.and_then(|at| self.drawn.formulas.get_mut(at)) {
                        formula.pieces += 1;
                    }
                    continue;
                };
                self.read.placed += 1;
                match zone {
                    Some(number) => {
                        let share = self.shares.entry((number, first)).or_insert(Share {
                            letters: 0,
                            from: gap,
                            to: gap,
                        });
                        share.letters += 1;
                        share.to = gap;
                    }
                    None => *self.prose.entry(first).or_default() += 1,
                }
                if let Some(number) = claim.stated {
                    // The glyph, whatever it reads as, is replaced once.
                    let held = self.replaced(number, block, style);
                    held.glyphs.push((c.clone(), 0));
                    held.at.push((stand, mark));
                    self.shut(&mut open, block);
                    break;
                }
                let goes_on = open.as_ref().is_some_and(|open| {
                    !cut && (open.place, open.zone, open.style) == (claim.at, zone, style)
                        && open.marks.last().is_some_and(|last| last.line == mark.line)
                });
                if !goes_on {
                    self.shut(&mut open, block);
                }
                let open = open.get_or_insert_with(|| Open {
                    place: claim.at,
                    zone,
                    style,
                    text: String::new(),
                    from: stand,
                    marks: Vec::new(),
                });
                open.text.push(letter);
                open.marks.push(mark);
            }
        }
        self.shut(&mut open, block);
    }

    /// What the text the element `number` states for its glyphs stands on, the
    /// first of them in the block `block` and set as `style` says.
    fn replaced(&mut self, number: u32, block: u32, style: Style) -> &mut Replaced {
        let held = self.drawn.replaced.entry(number);
        held.or_insert_with(|| Replaced {
            block,
            style,
            ..Replaced::default()
        })
    }

    /// How `c` is set.
    fn style(&mut self, c: &TextChar) -> Style {
        let last = self.face.and_then(|at| self.drawn.faces.get(at as usize));
        let same = last.zip(c.font.as_ref());
        if !same.is_some_and(|(last, own)| Arc::ptr_eq(last, own) || last == own) {
            let Drawn {
                faces,
                face_numbers,
                leaning,
                ..
            } = &mut *self.drawn;
            self.leans = c.font.as_ref().is_some_and(|own| leaning.lean(own));
            self.face = c.font.as_ref().map(|own| {
                *face_numbers.entry(own.clone()).or_insert_with(|| {
                    faces.push(own.clone());
                    u32::try_from(faces.len() - 1).unwrap_or(u32::MAX)
                })
            });
        }
        // A mark over a letter, whose box may have no width, leans as that does.
        self.slanted = marks::is_slanted(&c.quad).unwrap_or(self.slanted);
        let language = c.lang.as_ref().map(|own| self.language(own));
        let has = |flag: CharFlags| c.flags.contains(flag);
        Style {
            size: tenths(c.size),
            face: self.face,
            marks: Marks {
                strong: has(CharFlags::BOLD) || has(CharFlags::SYNTHETIC_BOLD),
                emphasis: self.leans || self.slanted,
                link: None,
            },
            language,
        }
    }

    /// The number that the language `own` is known by.
    fn language(&mut self, own: &Arc<str>) -> u32 {
        let Drawn {
            languages,
            language_numbers,
            ..
        } = &mut *self.drawn;
        let known = self
            .language
            .and_then(|at| Some((at, languages.get(at as usize)?)));
        if let Some((at, _)) = known.filter(|(_, last)| Arc::ptr_eq(last, own) || *last == own) {
            return at;
        }
        let number = language_numbers.get(own).copied().unwrap_or_else(|| {
            languages.push(own.clone());
            let number = u32::try_from(languages.len() - 1).unwrap_or(u32::MAX);
            language_numbers.insert(own.clone(), number);
            number
        });
        self.language = Some(number);
        number
    }

    /// Puts the piece being read where it belongs.
    fn shut(&mut self, open: &mut Option<Open>, block: u32) {
        let Some(open) = open.take() else {
            return;
        };
        let Some(mark) = Mark::round(open.marks.iter().copied()) else {
            return;
        };
        if let Some(formula) = open.zone.and_then(|at| self.drawn.formulas.get_mut(at)) {
            formula.pieces += 1;
            formula.placed = true;
        }
        let atom = self.drawn.push(&open.text, &[mark], |text, marks| Piece {
            text,
            style: open.style,
            from: open.from,
            to: open.from,
            inner: None,
            marks,
            block,
            zone: open.zone,
        });
        self.drawn.at.entry(open.place).or_default().push(atom);
    }

    /// Puts the text `text`, which a property list states for a sequence that
    /// draws no character of it, at the place `claim`.
    pub(super) fn stated(&mut self, claim: Place, text: &str) {
        let line = self.drawn.line_alone(self.page);
        let block = self.block();
        let text: String = text
            .chars()
            .map(|c| if collapses(c) { ' ' } else { c })
            .collect();
        let stand = Stand { line, gap: 0 };
        let mark = [Mark::nowhere(line)];
        for (at, (range, space)) in pieces_of(&text).into_iter().enumerate() {
            let text = text.get(range).unwrap_or_default();
            let atom = self.drawn.push(text, &mark, |text, marks| Piece {
                text,
                style: Style::default(),
                from: stand,
                to: stand,
                inner: (space || at > 0).then_some(space),
                marks,
                block,
                zone: None,
            });
            self.drawn.at.entry(claim.at).or_default().push(atom);
        }
    }

    /// Ends the page: says which line each formula is written in, the first of
    /// those that have the most text beside it, or else the most of the formula.
    pub(super) fn finish(self) -> Counted {
        let mut most: BTreeMap<usize, (usize, usize)> = BTreeMap::new();
        for ((number, line), share) in self.shares {
            let prose = self.prose.get(&line).copied().unwrap_or(0);
            let has = (prose, share.letters);
            if most.get(&number).is_some_and(|most| has <= *most) {
                continue;
            }
            most.insert(number, has);
            if let Some(formula) = self.drawn.formulas.get_mut(number) {
                let stand = |gap: u32| Stand { line, gap };
                (formula.from, formula.to) = (stand(share.from), stand(share.to));
            }
        }
        self.read
    }
}

/// A piece as it is read off its line.
struct Open {
    place: u32,
    zone: Option<usize>,
    style: Style,
    text: String,
    from: Stand,
    marks: Vec<Mark>,
}

/// How many characters stand before each of `line`'s along it, of those drawn
/// on the line it is on: white space, and a glyph with no text, stand between
/// no two.
fn ranks(line: &TextLine, on: &[usize], frame: &Line) -> Vec<u32> {
    let mut order: Vec<(usize, f64, usize)> = line
        .chars
        .iter()
        .zip(on)
        .enumerate()
        .map(|(at, (c, on))| (*on, frame.middle(&c.quad), at))
        .collect();
    crate::sort::by(&mut order, |a, b| {
        a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)).then(a.2.cmp(&b.2))
    });
    let mut out = vec![0u32; line.chars.len()];
    let mut before = 0u32;
    for (_, _, at) in order {
        if let Some(slot) = out.get_mut(at) {
            *slot = before;
        }
        let text = line.chars.get(at).map_or("", |c| c.text.as_str());
        before += u32::from(text.chars().any(|c| !collapses(c)));
    }
    out
}

/// What a block is put together from.
#[derive(Clone, Debug)]
enum Part {
    /// A piece, in [`Drawn::pieces`], and what it is marked with.
    Piece(usize, Marks),
    /// An image, with its drawings in [`Drawn::images`], and where the link goes that
    /// is round it.
    Image(ExportImage, Vec<usize>, Option<u32>),
    /// What comes after stands apart from what came before.
    Apart,
}

/// A block's parts, in the order they are read.
#[derive(Clone, Debug, Default)]
pub(crate) struct Composer {
    parts: Vec<Part>,
    /// The page's block of lines the last piece is in.
    pub(crate) block: Option<u32>,
}

/// What one part of a block is in the text that they make together
/// ([`Composer::laid`]), and whether a space sets it apart from what is before it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Laid {
    /// Nothing: it says nothing, or is read in the formula that it is a part of.
    Nothing,
    /// The characters it has there.
    Text { space: bool, text: String },
    /// The formula of this number, in [`Drawn::formulas`].
    Formula { space: bool, number: usize },
    /// The image it is.
    Image { space: bool },
}

/// A block's text put together.
#[derive(Debug)]
pub(super) struct Composed {
    pub(super) content: Vec<Inline>,
    pub(super) provenance: Provenance,
    /// The formulas written in it, in [`Drawn::formulas`].
    pub(super) formulas: Vec<usize>,
}

impl Composed {
    /// The block it is where nothing says it is a heading: an image or a
    /// formula by itself is one, and no paragraph.
    pub(super) fn block(self) -> ExportBlock {
        let Composed {
            content,
            provenance,
            ..
        } = self;
        match <[Inline; 1]>::try_from(content) {
            Ok([Inline::Image(image)]) => ExportBlock::Image { image, provenance },
            Ok([Inline::Formula(formula)]) => ExportBlock::Formula {
                formula,
                provenance,
            },
            Ok(content) => ExportBlock::Paragraph {
                content: content.into(),
                provenance,
            },
            Err(content) => ExportBlock::Paragraph {
                content,
                provenance,
            },
        }
    }
}

impl Composer {
    /// Adds the piece `at` of `drawn`, marked with `marks`, after what the block
    /// has.
    pub(super) fn piece(&mut self, drawn: &Drawn, at: usize, marks: Marks) {
        if let Some(piece) = drawn.pieces.get(at) {
            self.block = Some(piece.block);
            self.parts.push(Part::Piece(at, marks));
        }
    }

    /// Adds the piece `at` of `drawn`, for a reader who marks it with what is round it.
    pub(crate) fn plain(&mut self, drawn: &Drawn, at: usize) {
        self.piece(drawn, at, Marks::default());
    }

    /// Adds an image, of which `drawings` are the drawings and which `link` is round.
    pub(crate) fn image(&mut self, image: ExportImage, drawings: &[usize], link: Option<u32>) {
        self.parts.push(Part::Image(image, drawings.to_vec(), link));
    }

    /// Sets what comes next apart from what the block has.
    pub(crate) fn apart(&mut self) {
        self.parts.push(Part::Apart);
    }

    /// The block's text, and where it is drawn; `None` where it says nothing.
    ///
    /// A formula is written where all that it is made of is this block's, at the
    /// first of that on its line. One a part of which is another's is no formula
    /// to a document that says the two are apart, and is its characters in each.
    pub(super) fn finish(self, drawn: &Drawn, inferred: bool) -> Option<Composed> {
        let (joined, formulas) = self.join(drawn, &|_| true, &mut |_, _, _| {});
        let (content, provenance) = joined.finish(drawn, inferred)?;
        Some(Composed {
            content,
            provenance,
            formulas,
        })
    }

    /// What each part is in the block's text, in their order and but for what sets them
    /// apart, for a writer that has something of its own to put between them. A formula
    /// is written as [`Composer::finish`] has it, and where `reads` it says so.
    pub(crate) fn laid(self, drawn: &Drawn, reads: &dyn Fn(usize) -> bool) -> Vec<Laid> {
        let mut parts: Vec<(Added, bool, Range<usize>)> = Vec::with_capacity(self.parts.len());
        let (joined, _) = self.join(drawn, reads, &mut |joined, from, added| {
            let own = joined.start.min(joined.text.len())..joined.text.len();
            parts.push((added, own.start > from, own));
        });
        // The hyphen that cuts a word is taken back once what goes on with it is met, so
        // a part ends where the next starts at the latest.
        let mut end = joined.text.trim_end().len();
        for (_, _, own) in parts
            .iter_mut()
            .rev()
            .filter(|(added, ..)| *added != Added::Nothing)
        {
            own.end = own.end.min(end);
            end = own.start;
        }
        let laid = parts.into_iter().map(|(added, space, own)| match added {
            Added::Nothing => Laid::Nothing,
            Added::Text => Laid::Text {
                space,
                text: joined.text.get(own).unwrap_or_default().to_owned(),
            },
            Added::Formula(number) => Laid::Formula { space, number },
            Added::Image => Laid::Image { space },
        });
        laid.collect()
    }

    /// The block's parts put together, and the formulas written in it: those of its own
    /// that `reads` lets be one. `each` is told of every part, what it added and how long
    /// the text was before it.
    fn join(
        self,
        drawn: &Drawn,
        reads: &dyn Fn(usize) -> bool,
        each: &mut dyn FnMut(&Joined, usize, Added),
    ) -> (Joined, Vec<usize>) {
        /// The parts of a formula the block has.
        #[derive(Clone, Copy)]
        struct Held {
            count: usize,
            /// The one it is written at, and whether that is on its line.
            at: usize,
            on: bool,
        }
        let mut held: BTreeMap<usize, Held> = BTreeMap::new();
        for (at, part) in self.parts.iter().enumerate() {
            let formula = match part {
                Part::Piece(piece, _) => drawn.formula_of(*piece),
                _ => None,
            };
            if let Some((number, on)) = formula {
                let count = 0;
                let held = held.entry(number).or_insert(Held { count, at, on });
                held.count += 1;
                if on && !held.on {
                    (held.at, held.on) = (at, on);
                }
            }
        }
        held.retain(|number, held| {
            let formula = drawn.formulas.get(*number);
            formula.is_some_and(|formula| formula.pieces == held.count) && reads(*number)
        });

        let mut out = Joined::default();
        for (at, part) in self.parts.into_iter().enumerate() {
            let from = out.text.len();
            let added = match part {
                Part::Apart => {
                    out.apart = true;
                    continue;
                }
                Part::Image(image, drawings, link) => {
                    out.image(drawn, image, &drawings, link);
                    Added::Image
                }
                Part::Piece(piece, marks) => {
                    let Some(piece) = drawn.pieces.get(piece) else {
                        continue;
                    };
                    let whole = piece
                        .zone
                        .and_then(|number| Some((number, held.get(&number)?)));
                    match whole {
                        Some((number, held)) if held.at == at => {
                            out.formula(drawn, number, marks.link);
                            Added::Formula(number)
                        }
                        // It is read in the formula.
                        Some(_) => Added::Nothing,
                        None if out.piece(drawn, piece, marks) => Added::Text,
                        None => Added::Nothing,
                    }
                }
            };
            each(&out, from, added);
        }
        (out, held.into_keys().collect())
    }
}

/// What a part of a block added to its text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Added {
    Nothing,
    Text,
    Formula(usize),
    Image,
}

/// A block's text as its parts are joined.
#[derive(Default)]
struct Joined {
    text: String,
    /// Where the last part of it starts.
    start: usize,
    /// Where each part of the text is drawn.
    spans: Vec<(Range<usize>, Mark)>,
    /// What each part of it is marked with, those that go on from one another alike
    /// as one, with what stands between them, and each image and formula by itself.
    marks: Vec<marks::Part>,
    /// Where the last piece or formula ends; `None` after an image.
    last: Option<Stand>,
    /// Whether what comes next stands apart.
    apart: bool,
}

impl Joined {
    /// Adds a piece, and says whether it has any text.
    fn piece(&mut self, drawn: &Drawn, piece: &Piece, marked: Marks) -> bool {
        let text = drawn.text_of(piece);
        let text = if self.text.is_empty() {
            text.trim_start()
        } else {
            text
        };
        if text.is_empty() {
            return false;
        }
        let marks = drawn.marks.get(piece.marks.clone()).unwrap_or_default();
        let quad = marks.first().map(|mark| mark.quad);
        let opened = self.join(piece.from, piece.inner, text, quad);
        if let Some(part) = self.marks.last_mut().filter(|_| opened) {
            // A letter dropped into the rows is marked as its word is.
            let letter = self.text.get(part.range.clone()).unwrap_or_default();
            if letter.chars().count() == 1 {
                part.marks = marked;
            }
        }
        let start = self.text.len();
        self.start = start;
        self.text.push_str(text);
        for mark in marks {
            self.spans.push((start..self.text.len(), *mark));
        }
        let alike = |last: &&mut marks::Part| last.object.is_none() && last.marks == marked;
        match self.marks.last_mut().filter(alike) {
            Some(last) => last.range.end = self.text.len(),
            None => self.marks.push(marks::Part {
                range: start..self.text.len(),
                marks: marked,
                object: None,
            }),
        }
        self.last = Some(piece.to);
        true
    }

    /// Adds the formula `number`, with the link that is round it: it stands on its
    /// line from the first of what that has of it to the last.
    fn formula(&mut self, drawn: &Drawn, number: usize, link: Option<u32>) {
        let Some(formula) = drawn.formulas.get(number) else {
            return;
        };
        let mark = Mark::alone(formula.line, formula.formula.zone.quad);
        self.join(formula.from, None, "\u{FFFC}", Some(mark.quad));
        let object = Box::new(formula.formula.clone());
        self.object(Inline::Formula(object), &[mark], link);
        self.last = Some(formula.to);
    }

    fn image(&mut self, drawn: &Drawn, image: ExportImage, drawings: &[usize], link: Option<u32>) {
        let marks: Vec<Mark> = drawings
            .iter()
            .filter_map(|at| drawn.images.get(*at))
            .map(|image| Mark::alone(image.line, image.quad))
            .collect();
        let quad = marks.first().map(|mark| mark.quad);
        let apart = std::mem::take(&mut self.apart) || !self.abuts(quad);
        if !self.text.is_empty() && apart {
            self.text.push(' ');
        }
        self.object(Inline::Image(image), &marks, link);
        self.last = None;
    }

    /// Whether `next` is drawn against the last thing the text has ([`abut`]).
    fn abuts(&self, next: Option<Quad>) -> bool {
        let last = self.spans.last().map(|(_, mark)| mark.quad);
        last.zip(next)
            .is_some_and(|(last, next)| abut(&last, &next))
    }

    /// Whether the text ends in a letter by itself that stands over more rows than
    /// `next` is on, beside the first of them, with less than a space of its own size
    /// between.
    fn is_initial(&self, next: Option<Quad>) -> bool {
        let mut letters = self.text.chars().rev();
        let alone = letters.next().is_some_and(char::is_alphabetic)
            && !letters.next().is_some_and(char::is_alphanumeric);
        let last = self.spans.last().map(|(_, mark)| mark.quad);
        let Some((last, next)) = last.zip(next).filter(|_| alone) else {
            return false;
        };
        let ((x0, y0, x1, y1), (left, foot, right, top)) = (last.bounds(), next.bounds());
        let (height, row) = (y1 - y0, top - foot);
        let gap = (left - x1).max(x0 - right);
        height >= DROPPED * row
            && foot >= y0 + row / 2.0
            && top <= y1 + row / 2.0
            && gap.abs() <= INSERTED_SPACE_GAP * height
    }

    fn object(&mut self, inline: Inline, marks: &[Mark], link: Option<u32>) {
        let start = self.text.len();
        self.start = start;
        self.text.push(OBJECT);
        for mark in marks {
            self.spans.push((start..self.text.len(), *mark));
        }
        self.marks.push(marks::Part {
            range: start..self.text.len(),
            marks: Marks {
                link,
                ..Marks::default()
            },
            object: Some(inline),
        });
    }

    /// Puts what stands between the last piece and the next, whose text is
    /// `text`, which begins at `from`, is `inner` in a text that is stated
    /// ([`Piece::inner`]) and is drawn at `quad`, or takes away the hyphen that cuts
    /// their word. Says whether what the text ends in is the initial of the word
    /// the next goes on.
    fn join(&mut self, from: Stand, inner: Option<bool>, text: &str, quad: Option<Quad>) -> bool {
        let apart = std::mem::take(&mut self.apart);
        if self.text.is_empty() {
            return false;
        }
        let mut initial = false;
        let space = match (self.last, inner) {
            _ if apart => true,
            (_, Some(space)) => space,
            (Some(last), None) if last.line == from.line => last.gap != from.gap,
            // The page has a line cut where a character stands off its
            // baseline, as an exponent does and the mark of a note.
            (Some(_), None) if self.abuts(quad) => false,
            (Some(_), None) if from.gap == 0 && self.is_initial(quad) => {
                initial = true;
                false
            }
            (Some(_), None) if hyphen_join(&self.text, Some(text)).is_some() => {
                self.text.pop();
                let end = self.text.len();
                if let Some(last) = self.marks.last_mut() {
                    last.range.end = last.range.end.min(end);
                }
                for (range, _) in self.spans.iter_mut().rev() {
                    if range.end <= end {
                        break;
                    }
                    *range = range.start.min(end)..end;
                }
                false
            }
            (Some(_), None) => !no_space_between(&self.text, text) && !ends_in_a_dash(&self.text),
            // After an image.
            (None, None) => !self.abuts(quad),
        };
        if space {
            self.text.push(' ');
        }
        initial
    }

    fn finish(mut self, drawn: &Drawn, inferred: bool) -> Option<(Vec<Inline>, Provenance)> {
        self.text.truncate(self.text.trim_end().len());
        if self.text.is_empty() {
            return None;
        }
        let first = self.spans.first();
        let page = first.and_then(|(_, mark)| drawn.page_of(mark.line));
        let ends = sentence_boundaries(&self.text);
        let mut ends = ends.into_iter().skip(1).peekable();
        let mut sentence = 0u32;
        let mut stretches: Vec<Stretch> = Vec::new();
        for (range, mark) in &self.spans {
            while ends.next_if(|end| *end <= range.start).is_some() {
                sentence = sentence.saturating_add(1);
            }
            let Some(next) = drawn.stretch(sentence, mark) else {
                continue;
            };
            match stretches.last_mut().filter(|last| last.beside(&next)) {
                Some(last) => last.take(&next),
                None => stretches.push(next),
            }
        }
        let goes = |link: u32, at: usize| {
            let after = self.spans.partition_point(|(range, _)| range.end <= at);
            let span = self.spans.get(after).or(self.spans.last());
            let page = span.and_then(|(_, mark)| drawn.page_of(mark.line));
            drawn.links.goes(link, page)
        };
        let content = marks::marked(&self.text, self.marks, goes);
        let provenance = Provenance {
            inferred,
            page,
            drawn: stretches,
        };
        Some((content, provenance))
    }
}

/// Where a part of one sentence of a block is drawn: on one line, its
/// characters beside each other.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Stretch {
    /// Which of the block's sentences.
    pub(super) sentence: u32,
    page: u32,
    line: u32,
    first: u32,
    last: u32,
    quad: Quad,
}

impl Stretch {
    /// Whether `next` is of the same sentence and stands against this on its
    /// line, with no character of anything else between.
    fn beside(&self, next: &Stretch) -> bool {
        self.sentence == next.sentence && self.touches(next)
    }

    fn touches(&self, other: &Stretch) -> bool {
        self.line == other.line
            && other.first <= self.last.saturating_add(1)
            && self.first <= other.last.saturating_add(1)
    }

    fn take(&mut self, other: &Stretch) {
        self.first = self.first.min(other.first);
        self.last = self.last.max(other.last);
        if let Some(quad) = oriented_union([self.quad, other.quad].into_iter()) {
            self.quad = quad;
        }
    }
}

/// The boxes of `stretches`, those that stand against each other on a line as
/// one, in the order the first of each is met.
pub(super) fn boxes<'s>(stretches: impl Iterator<Item = &'s Stretch>) -> Vec<ExportBox> {
    let mut lines: BTreeMap<u32, Vec<(usize, Stretch)>> = BTreeMap::new();
    for (at, stretch) in stretches.enumerate() {
        lines.entry(stretch.line).or_default().push((at, *stretch));
    }
    let mut out: Vec<(usize, Stretch)> = Vec::new();
    for mut line in lines.into_values() {
        crate::sort::by_key(&mut line, |(_, stretch)| (stretch.first, stretch.last));
        let mut whole: Option<(usize, Stretch)> = None;
        for (at, stretch) in line {
            match whole.as_mut().filter(|(_, whole)| whole.touches(&stretch)) {
                Some((first, whole)) => {
                    *first = at.min(*first);
                    whole.take(&stretch);
                }
                None => out.extend(whole.replace((at, stretch))),
            }
        }
        out.extend(whole);
    }
    crate::sort::by_key(&mut out, |(at, _)| *at);
    out.into_iter()
        .map(|(_, stretch)| ExportBox {
            page: stretch.page,
            quad: stretch.quad,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The boxes of a text stand in its order: that of a formula between those of
    /// the words on its two sides, though these are of one line and it is of none;
    /// and of a line whose parts read against each other, one box for what stands
    /// together, where the first of it is read.
    #[test]
    fn boxes_stand_in_the_order_of_what_they_hold() {
        let at = |line: u32, first: u32, last: u32| {
            let x = |at: u32| 10.0 * f64::from(at);
            let foot = -20.0 * f64::from(line);
            Stretch {
                sentence: 0,
                page: 0,
                line,
                first,
                last,
                quad: Quad {
                    ul: (x(first), foot + 10.0),
                    ur: (x(last + 1), foot + 10.0),
                    ll: (x(first), foot),
                    lr: (x(last + 1), foot),
                },
            }
        };
        let read = |stretches: &[Stretch]| -> Vec<(f64, f64, f64)> {
            let bounds = boxes(stretches.iter())
                .into_iter()
                .map(|at| at.quad.bounds());
            bounds
                .map(|(left, foot, right, _)| (foot, left, right))
                .collect()
        };
        // Two words, a formula, two words of the first line and one of the next.
        assert_eq!(
            read(&[
                at(1, 0, 1),
                at(1, 2, 3),
                at(7, 0, 0),
                at(1, 6, 7),
                at(1, 8, 9),
                at(2, 0, 4)
            ]),
            [
                (-20.0, 0.0, 40.0),
                (-140.0, 0.0, 10.0),
                (-20.0, 60.0, 100.0),
                (-40.0, 0.0, 50.0),
            ]
        );
        // One read from the right, with a word in it that is read from the left.
        assert_eq!(
            read(&[at(1, 6, 8), at(1, 2, 3), at(1, 4, 5), at(1, 0, 0)]),
            [(-20.0, 20.0, 90.0), (-20.0, 0.0, 10.0)]
        );
    }

    /// A text is cut at its spaces and wherever a sentence may end, a mark
    /// folded into the character before it, so that each of its sentences is a
    /// whole number of its pieces.
    #[test]
    fn a_text_is_cut_wherever_a_sentence_may_end() {
        let text = " Dr. No?! (Yes.)Then\u{301} 3.5.\u{301}x ";
        let read = pieces_of(text).into_iter();
        let read: Vec<(&str, bool)> = read.map(|(range, space)| (&text[range], space)).collect();
        assert_eq!(
            read,
            [
                ("Dr.", true),
                ("No?", true),
                ("!", false),
                ("(", true),
                ("Yes.", false),
                (")", false),
                ("Then\u{301}", false),
                ("3.", true),
                ("5.\u{301}", false),
                ("x", false),
            ]
        );
        let ends: Vec<usize> = pieces_of(text).iter().map(|(range, _)| range.end).collect();
        for end in sentence_boundaries(text) {
            let end = text[..end].trim_end().len();
            assert!(end == 0 || ends.contains(&end), "{end} of {ends:?}");
        }
    }
}
