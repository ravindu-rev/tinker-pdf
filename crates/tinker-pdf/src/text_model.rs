//! The richer structured-text model (`docs/design/structured-text.md`,
//! ROADMAP FT-18): a page's text with the vector graphics it paints beside
//! it, as blocks of their own, computed only when the model is asked for.
//!
//! [`Page::text_model`] interprets the page **once, into a tee**
//! (`crate::observe`): the observer hands every call the text device
//! implements to a [`TextDevice`](tinker_pdf_content::TextDevice) reading as
//! [`Page::text_with`] reads with the model's [`TextOptions`], and keeps each
//! path the page fills or strokes ([`Painted`]). The facade's own steps after
//! the device — ruling 14's order, then the held boxes and the character
//! options — read that page as they read `Page::text_with`'s, so the model's
//! text is that page, character for character; [`Page::text`] collects no
//! path.
//!
//! # Vector blocks
//!
//! Each path the page fills or strokes is a [`VectorBlock`]: its box, the
//! enclosing rectangle of its points in default user space — control points
//! included, a stroked path's grown by half its device width on every side —
//! cut to the rectangular clip in force, and its [`VectorFlags`]. A fill
//! followed at once by a stroke of the same segments, the interpreter's `B`,
//! `B*`, `b` and `b*` (8.5.3.1), is one block flagged both. A path the clip
//! leaves nothing of is not on the page and is not a block; one painted under
//! a clip that is no rectangle is kept whole and flagged
//! [`VectorFlags::CLIP_UNKNOWN`]. A path in a hidden layer (8.11.3.2) is not
//! kept, and one an `/Artifact` scope (14.8.2.2) paints is kept and flagged
//! [`VectorFlags::ARTIFACT`]. A path painted inside a text object is a Type 3
//! glyph's ink — 8.9.7 and Figure 9 leave painting there to a glyph's
//! procedure — and the glyph is a character, not a block: the observer's rule
//! for the images it keeps.
//!
//! **Rectangles and rules.** A block is a [`VectorFlags::RECTANGLE`] where its
//! one subpath is four straight sides meeting at right angles, to a
//! thousandth of a point, at any turn: its corners a parallelogram whose
//! diagonals are equal, and, where it is only stroked, closed, so the stroke
//! draws all four. It is a [`VectorFlags::RULE`] where it is a straight
//! segment stroked no wider than 2 points, or a filled rectangle whose shorter
//! side is 2 points or less — the table inference's `RULE_MAX_WIDTH`, since a
//! rule's weight is set in points. A rule has a centre line and a width: a
//! stroke's segment, lengthened by half its width at each end under a round or
//! a projecting cap (8.4.3.3), and its device width; a rectangle's long axis
//! and its shorter side, a stroke round a filled rectangle growing both by its
//! width.
//!
//! **Abutting rules merge.** Two rules lie on one line where they are parallel
//! to within 0.5 point over the longer one's length (`RULE_SLANT`) and their
//! centre lines are at most half the wider one's width apart across, or a
//! quarter of a point where that is less; they abut where they also meet
//! within 1 point along, overlap included. Rules that a chain of abutting
//! pairs links are one block: its box the union of theirs, its centre line
//! their union along the longest one's direction, and its width the wider. A
//! producer that underlines a word or rules a table cell by cell draws its
//! rules end to end, touching or a hair apart, and 1 point is under the word
//! space of body text, so underlines a space apart stay apart. A pair is
//! measured in its longer rule's frame, and the rules that join are the
//! connected parts of the relation, found by a sweep over the rules' boxes,
//! so the answer does not depend on the order they were drawn in. A merged
//! block is filled, stroked or of unknown clip where a piece of it is, and a
//! rectangle or an artifact where every piece is.
//!
//! **Held back, so no rule splits a line.** Each block records how many glyphs
//! the page had shown when it was painted, the count
//! [`TextChar::glyph`](crate::TextChar::glyph) places glyphs by, and stands
//! after the text block holding the last glyph shown before it —
//! [`VectorBlock::after`], `None` where none was — so a rule drawn between two
//! pieces of one line stands after the block holding the line, never inside
//! it. A merged block stands where its last piece was painted, and
//! [`ModelPage::vectors`] keeps the order painted, so blocks that stand after
//! one text block keep it too.
//!
//! **The cap.** At most [`MAX_VECTOR_BLOCKS`] a page: a page that paints more
//! keeps none and says how many it painted
//! ([`ModelWarning::TooManyVectorBlocks`]), rather than reading a first part
//! of its stream for blocks and saying something false about the rest.

use tinker_pdf_content::{Clip, GraphicsState, LineCap, PageFrame, PathSegment, TextPage};

use crate::observe::{self, RULE_MAX_WIDTH, RULE_SLANT};
use crate::{Page, TextOptions};

/// How many vector blocks one page keeps (`docs/design/structured-text.md`,
/// "Vector blocks").
///
/// The blocks are kept as the page paints them, and merging abutting rules
/// compares each with those whose boxes meet its own, so what a page's model
/// holds and does grows with the paths it paints. Past this the page keeps no
/// block at all and [`ModelWarning::TooManyVectorBlocks`] says how many it
/// painted; its text is untouched.
///
/// | | Blocks |
/// | --- | --- |
/// | The most any fixture in this repository spends: the one built to spend it | 16 384 |
/// | Any other fixture here: a page painting each kind of block | 9 |
/// | A 200-page comic archive | 0 |
/// | A 200-page fixed document | 2 000 |
/// | A 300-page reflowable book | 240 |
/// | **This cap** | **16 384** |
///
/// `MAX_TABLE_RULES`' figure, for the table rules' reason: the fixed
/// document is gap 30's yardstick, 2 000 drawable elements a page, each a
/// path; a comic page is one image and paints no path; and the book is the
/// table inference's arithmetic about what the EPUB path draws, a forty-cell
/// table bordered cell by cell, each border four filled rectangles, rounded
/// up — a path a rule. At the cap the merging sweep compares at most 2^27
/// pairs of boxes, a fraction of a second.
pub const MAX_VECTOR_BLOCKS: usize = 1 << 14;

/// How far along two rules' ends may stand apart and still abut, in points.
const RULE_JOIN: f64 = 1.0;

/// The least distance across two rules' centre lines may be and still lie on
/// one line, in points: what lets two hairlines a hair apart join.
const RULE_ACROSS: f64 = 0.25;

/// How far a corner may stand from where a rectangle puts it, and a point
/// from a straight segment's line, and still be one, in points.
const SHAPE_TOLERANCE: f64 = 0.001;

/// How far the merging sweep grows each rule's box before it compares two:
/// over what two abutting rules' boxes can stand apart, 1 point along and
/// a centre line's tolerance across, at any turn.
const SWEEP_REACH: f64 = 2.0;

/// What [`Page::text_model`] reads.
///
/// `Default` reads the page's text as [`Page::text`] reads it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ModelOptions {
    /// How the page's text is read: the model's text is
    /// [`Page::text_with`]'s for these options, to the character.
    pub text: TextOptions,
}

/// One page's model (`docs/design/structured-text.md`): its text and the
/// vector graphics it paints, as [`Page::text_model`] builds them.
#[derive(Clone, Debug)]
pub struct ModelPage {
    /// The page's zero-based index in its document.
    pub index: u32,
    /// Where the page's text sits: [`Page::text_frame`].
    pub frame: PageFrame,
    /// The page's text, [`Page::text_with`]'s for the model's text options.
    pub text: TextPage,
    /// Each path the page paints, as a block, abutting rules merged, in the
    /// order painted: at most [`MAX_VECTOR_BLOCKS`], and none on a page that
    /// paints more.
    pub vectors: Vec<VectorBlock>,
    /// What building the model had to tolerate.
    pub warnings: Vec<ModelWarning>,
}

/// One path a page paints, or rules it paints end to end
/// (`docs/design/structured-text.md`, "Vector blocks").
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VectorBlock {
    /// The enclosing rectangle of the path's points, `(x0, y0, x1, y1)` in
    /// default user space: control points included, a stroked path's grown
    /// by half its device width on every side, and cut to the rectangular
    /// clip in force; for merged rules, the union of theirs.
    pub bbox: (f64, f64, f64, f64),
    /// What the path is and how it was painted.
    pub flags: VectorFlags,
    /// The text block this one stands after, an index into
    /// [`TextPage::blocks`] of [`ModelPage::text`]: the block holding the
    /// last glyph shown before the path was painted, or `None` where none
    /// was, which stands before every text block.
    pub after: Option<usize>,
}

/// What a vector block is and how it was painted, a bit a flag
/// (`docs/design/structured-text.md`, "Vector blocks").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct VectorFlags(u16);

impl VectorFlags {
    /// Filled (8.5.3.3).
    pub const FILLED: VectorFlags = VectorFlags(1);
    /// Stroked (8.5.3.2).
    pub const STROKED: VectorFlags = VectorFlags(1 << 1);
    /// One subpath of four straight sides meeting at right angles, at any
    /// turn.
    pub const RECTANGLE: VectorFlags = VectorFlags(1 << 2);
    /// A straight segment stroked no wider than 2 points, or a filled
    /// rectangle whose shorter side is 2 points or less; or such rules
    /// painted end to end, merged.
    pub const RULE: VectorFlags = VectorFlags(1 << 3);
    /// Painted inside an `/Artifact` scope (14.8.2.2).
    pub const ARTIFACT: VectorFlags = VectorFlags(1 << 7);
    /// Painted under a clip that is no rectangle, which this reading does not
    /// intersect: kept whole, whether all of it shows not known.
    pub const CLIP_UNKNOWN: VectorFlags = VectorFlags(1 << 8);

    /// Whether every flag of `other` is set here.
    #[must_use]
    pub fn contains(self, other: VectorFlags) -> bool {
        self.0 & other.0 == other.0
    }

    /// Sets every flag of `other`.
    pub fn insert(&mut self, other: VectorFlags) {
        self.0 |= other.0;
    }

    /// The flags of both.
    #[must_use]
    pub fn union(self, other: VectorFlags) -> VectorFlags {
        VectorFlags(self.0 | other.0)
    }

    /// The flags set in both.
    fn both(self, other: VectorFlags) -> VectorFlags {
        VectorFlags(self.0 & other.0)
    }
}

/// Something building a page's model could not do exactly.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModelWarning {
    /// The page painted more paths than [`MAX_VECTOR_BLOCKS`], so it keeps no
    /// vector block rather than a first part of them; its text is read as
    /// ever.
    TooManyVectorBlocks {
        /// How many it painted.
        drawn: usize,
    },
}

impl Page {
    /// The page's model (`docs/design/structured-text.md`): its text, read as
    /// [`Page::text_with`] reads it with `options.text`, and each path it
    /// paints as a [`VectorBlock`], abutting rules merged, each standing
    /// after the text block holding the last glyph shown before it.
    ///
    /// The page is interpreted once, into a tee that hands the text device
    /// what it reads and keeps the paths beside it; [`Page::text`] keeps
    /// none.
    #[must_use]
    pub fn text_model(&self, options: &ModelOptions) -> ModelPage {
        let (text, held, painted) = observe::read_model(self, &options.text);
        let text = self.text_in_order(text, &options.text);
        let text = self.text_in_boxes(text, held, &options.text);
        let (vectors, warnings) = painted.into_blocks(&text);
        ModelPage {
            index: self.index(),
            frame: self.text_frame(),
            text,
            vectors,
            warnings,
        }
    }
}

/// What the observer knows of the moment a path is painted.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Paint {
    /// The clip in force, the text device's
    /// ([`tinker_pdf_content::TextDevice::clip`]).
    pub clip: Clip,
    /// How many glyphs the page had shown: the next one's place,
    /// [`TextChar::glyph`](crate::TextChar::glyph).
    pub shown: u32,
    /// Whether an `/Artifact` scope is open.
    pub artifact: bool,
}

/// The paths a page paints, as the observer's tee hands them over for the
/// model, each made a block as it is painted.
#[derive(Debug, Default)]
pub(crate) struct Painted {
    /// The blocks kept, in the order painted: at most [`MAX_VECTOR_BLOCKS`].
    blocks: Vec<Drawn>,
    /// How many blocks the page painted, counted past the cap.
    drawn: usize,
    /// A fill not yet made a block, held in case a stroke of the same
    /// segments follows it at once: what it was painted under.
    pending: Option<Paint>,
    /// The pending fill's path.
    path: Vec<PathSegment>,
}

impl Painted {
    /// A path filled: held until the next call says whether a stroke of the
    /// same segments follows it at once.
    pub(crate) fn fill(&mut self, path: &[PathSegment], paint: Paint) {
        self.flush();
        self.path.clear();
        self.path.extend_from_slice(path);
        self.pending = Some(paint);
    }

    /// A path stroked: one block with the fill before it where that filled
    /// the same segments, and a block of its own otherwise.
    pub(crate) fn stroke(&mut self, path: &[PathSegment], state: &GraphicsState, paint: Paint) {
        let stroke = Stroke::of(state);
        match self.pending.take() {
            Some(filled) if self.path.as_slice() == path => {
                let block = Drawn::of(path, true, Some(stroke), filled);
                self.keep(block);
            }
            pending => {
                self.pending = pending;
                self.flush();
                let block = Drawn::of(path, false, Some(stroke), paint);
                self.keep(block);
            }
        }
    }

    /// Any other call: a fill held is no fill of a `B`, and is a block of
    /// its own.
    pub(crate) fn flush(&mut self) {
        if let Some(paint) = self.pending.take() {
            let block = Drawn::of(&self.path, true, None, paint);
            self.keep(block);
        }
    }

    /// Counts `block`, where the page shows one, and keeps it under the cap.
    fn keep(&mut self, block: Option<Drawn>) {
        if let Some(block) = block {
            self.drawn = self.drawn.saturating_add(1);
            if self.blocks.len() < MAX_VECTOR_BLOCKS {
                self.blocks.push(block);
            }
        }
    }

    /// The page's vector blocks, abutting rules merged, each standing after
    /// the block of `text` its painting follows; and what the model had to
    /// tolerate. None past the cap.
    pub(crate) fn into_blocks(mut self, text: &TextPage) -> (Vec<VectorBlock>, Vec<ModelWarning>) {
        self.flush();
        if self.drawn > MAX_VECTOR_BLOCKS {
            return (
                Vec::new(),
                vec![ModelWarning::TooManyVectorBlocks { drawn: self.drawn }],
            );
        }
        let blocks = merge_rules(self.blocks);
        let places = glyph_places(text);
        let blocks = blocks
            .iter()
            .map(|block| VectorBlock {
                bbox: block.bbox,
                flags: block.flags,
                after: standing_after(&places, block.shown),
            })
            .collect();
        (blocks, Vec::new())
    }
}

/// Each glyph's place among those the page showed
/// ([`TextChar::glyph`](crate::TextChar::glyph)), with the index of the text
/// block holding its character, in order of place.
fn glyph_places(text: &TextPage) -> Vec<(u32, usize)> {
    let mut places: Vec<(u32, usize)> = text
        .blocks()
        .iter()
        .enumerate()
        .flat_map(|(at, block)| {
            block
                .lines
                .iter()
                .flat_map(|line| line.chars.iter())
                .filter_map(move |c| c.glyph.map(|glyph| (glyph, at)))
        })
        .collect();
    places.sort_unstable();
    places
}

/// The text block a vector block painted when `shown` glyphs had been shown
/// stands after: the one holding the last glyph shown before it, `None`
/// where no glyph a character holds was.
fn standing_after(places: &[(u32, usize)], shown: u32) -> Option<usize> {
    let before = places.partition_point(|(glyph, _)| *glyph < shown);
    before
        .checked_sub(1)
        .and_then(|last| places.get(last))
        .map(|(_, block)| *block)
}

/// How a path was stroked: its width in device space, the line width carried
/// by the CTM's expansion as the observer reads a rule's, and its cap.
#[derive(Clone, Copy, Debug)]
struct Stroke {
    width: f64,
    cap: LineCap,
}

impl Stroke {
    fn of(state: &GraphicsState) -> Stroke {
        Stroke {
            width: state.line_width.abs() * state.ctm.expansion(),
            cap: state.line_cap,
        }
    }
}

/// A painted path as a block, before rules are merged.
#[derive(Clone, Debug)]
struct Drawn {
    /// `(x0, y0, x1, y1)`, cut to the clip.
    bbox: (f64, f64, f64, f64),
    flags: VectorFlags,
    /// Its centre line and width, where it is a rectangle or a stroked
    /// straight segment and the clip left the band one.
    band: Option<Band>,
    /// How many glyphs the page had shown when it was painted.
    shown: u32,
}

impl Drawn {
    /// The block `path` paints, filled where `filled`, stroked as `stroke`
    /// says where it is one, under `paint`: `None` where the page shows
    /// nothing of it — a path of no point, a coordinate or a width that is
    /// no number, or a box the clip leaves empty.
    fn of(
        path: &[PathSegment],
        filled: bool,
        stroke: Option<Stroke>,
        paint: Paint,
    ) -> Option<Drawn> {
        let (x0, y0, x1, y1) = points_bounds(path)?;
        let width = match stroke {
            Some(stroke) if !stroke.width.is_finite() => return None,
            Some(stroke) => stroke.width,
            None => 0.0,
        };
        let half = width / 2.0;
        let mut bbox = (x0 - half, y0 - half, x1 + half, y1 + half);
        let mut flags = VectorFlags::default();
        if filled {
            flags.insert(VectorFlags::FILLED);
        }
        if stroke.is_some() {
            flags.insert(VectorFlags::STROKED);
        }
        let mut band = None;
        match shape(path) {
            Shape::Rectangle(corners, closed) if filled || closed => {
                flags.insert(VectorFlags::RECTANGLE);
                if let Some(rectangle) = Band::of_rectangle(&corners) {
                    if filled && rectangle.width <= RULE_MAX_WIDTH {
                        flags.insert(VectorFlags::RULE);
                    }
                    band = Some(rectangle.grown(width));
                }
            }
            Shape::Straight(from, to) => {
                if let Some(stroke) = stroke {
                    let cap = if stroke.cap == LineCap::Butt {
                        0.0
                    } else {
                        half
                    };
                    if let Some(segment) = Band::new(from, to, width) {
                        if width <= RULE_MAX_WIDTH {
                            flags.insert(VectorFlags::RULE);
                        }
                        band = Some(segment.lengthened(cap));
                    }
                }
            }
            _ => {}
        }
        if paint.artifact {
            flags.insert(VectorFlags::ARTIFACT);
        }
        match paint.clip {
            Clip::Open => {}
            Clip::Shaped => flags.insert(VectorFlags::CLIP_UNKNOWN),
            Clip::Rect(cx0, cy0, cx1, cy1) => {
                bbox = (
                    bbox.0.max(cx0),
                    bbox.1.max(cy0),
                    bbox.2.min(cx1),
                    bbox.3.min(cy1),
                );
                // Nothing of it is left on the page; a box with a coordinate
                // that is no number is no box either.
                if !(bbox.0 <= bbox.2 && bbox.1 <= bbox.3) {
                    return None;
                }
                band = band.and_then(|band| band.cut((cx0, cy0, cx1, cy1)));
            }
        }
        Some(Drawn {
            bbox,
            flags,
            band,
            shown: paint.shown,
        })
    }
}

/// The enclosing rectangle of every point of `path`, control points
/// included: `None` for a path of no point or with one that is no number.
fn points_bounds(path: &[PathSegment]) -> Option<(f64, f64, f64, f64)> {
    let mut bounds: Option<(f64, f64, f64, f64)> = None;
    for segment in path {
        let points: &[(f64, f64)] = &match *segment {
            PathSegment::MoveTo { x, y } | PathSegment::LineTo { x, y } => [(x, y); 3],
            PathSegment::CurveTo {
                x1,
                y1,
                x2,
                y2,
                x3,
                y3,
            } => [(x1, y1), (x2, y2), (x3, y3)],
            PathSegment::Close => continue,
        };
        for &(x, y) in points {
            if !(x.is_finite() && y.is_finite()) {
                return None;
            }
            bounds = Some(match bounds {
                None => (x, y, x, y),
                Some((x0, y0, x1, y1)) => (x0.min(x), y0.min(y), x1.max(x), y1.max(y)),
            });
        }
    }
    bounds
}

/// What a path's one subpath is, as far as the flags go.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Shape {
    /// Four straight sides meeting at right angles: the corners in order,
    /// and whether the subpath is closed — a `Close`, or a fourth side back
    /// to its start — so a stroke draws all four.
    Rectangle([(f64, f64); 4], bool),
    /// Straight segments whose points lie on one line: its two ends.
    Straight((f64, f64), (f64, f64)),
    /// Anything else: a curve, a bent line, more than one subpath.
    Other,
}

/// What `path` is: a rectangle at any turn, a straight segment, or neither.
fn shape(path: &[PathSegment]) -> Shape {
    let mut points: Vec<(f64, f64)> = Vec::new();
    let mut closed = false;
    for (at, segment) in path.iter().enumerate() {
        match *segment {
            PathSegment::MoveTo { x, y } if at == 0 => points.push((x, y)),
            // A rectangle has five points at the most and a straight segment
            // any number; past a `Close` a new subpath begins.
            PathSegment::LineTo { x, y } if at > 0 && !closed => points.push((x, y)),
            PathSegment::Close if at > 0 => closed = true,
            _ => return Shape::Other,
        }
    }
    if let Some(corners) = rectangle_corners(&points) {
        let back_to_start = points.len() == 5;
        return Shape::Rectangle(corners, closed || back_to_start);
    }
    straight(&points).map_or(Shape::Other, |(from, to)| Shape::Straight(from, to))
}

/// The four corners of `points` where they are a rectangle's, to
/// [`SHAPE_TOLERANCE`]: four of them, or five with the last back at the
/// first, making a parallelogram whose diagonals are equal, with no side
/// shorter than the tolerance.
fn rectangle_corners(points: &[(f64, f64)]) -> Option<[(f64, f64); 4]> {
    let corners: [(f64, f64); 4] = match points {
        [a, b, c, d] => [*a, *b, *c, *d],
        [a, b, c, d, e] if distance(*a, *e) <= SHAPE_TOLERANCE => [*a, *b, *c, *d],
        _ => return None,
    };
    let [a, b, c, d] = corners;
    // A parallelogram: its diagonals bisect each other.
    let parallelogram = distance((a.0 + c.0, a.1 + c.1), (b.0 + d.0, b.1 + d.1)) <= SHAPE_TOLERANCE;
    // With equal diagonals, its corners are right angles.
    let square_cornered = (distance(a, c) - distance(b, d)).abs() <= SHAPE_TOLERANCE;
    let sides = distance(a, b) > SHAPE_TOLERANCE && distance(b, c) > SHAPE_TOLERANCE;
    (parallelogram && square_cornered && sides).then_some(corners)
}

/// The two ends of `points` where they lie on one line, to
/// [`SHAPE_TOLERANCE`], and span more than it.
fn straight(points: &[(f64, f64)]) -> Option<((f64, f64), (f64, f64))> {
    let first = *points.first()?;
    let far = points
        .iter()
        .copied()
        .max_by(|a, b| distance(first, *a).total_cmp(&distance(first, *b)))?;
    let length = distance(first, far);
    if length.is_nan() || length <= SHAPE_TOLERANCE {
        return None;
    }
    let u = ((far.0 - first.0) / length, (far.1 - first.1) / length);
    let mut low = (0.0f64, first);
    let mut high = (0.0f64, first);
    for &p in points {
        let (dx, dy) = (p.0 - first.0, p.1 - first.1);
        if (dx * u.1 - dy * u.0).abs() > SHAPE_TOLERANCE {
            return None;
        }
        let along = dx * u.0 + dy * u.1;
        if along < low.0 {
            low = (along, p);
        }
        if along > high.0 {
            high = (along, p);
        }
    }
    Some((low.1, high.1))
}

fn distance(a: (f64, f64), b: (f64, f64)) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

fn dot(a: (f64, f64), b: (f64, f64)) -> f64 {
    a.0 * b.0 + a.1 * b.1
}

/// A rectangle as a centre line and a width, in a frame of its own: what a
/// rule is, and what the merging reads.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Band {
    /// The unit direction along: `x` positive, or `x` zero and `y` positive.
    u: (f64, f64),
    /// The centre line's extent along, from its nearer end to its further.
    lo: f64,
    hi: f64,
    /// The centre line's place across, along `(-u.1, u.0)`.
    at: f64,
    /// Its width across.
    width: f64,
}

impl Band {
    /// The band `width` wide whose centre line runs from `p` to `q`; `None`
    /// where they are one point.
    fn new(p: (f64, f64), q: (f64, f64), width: f64) -> Option<Band> {
        let length = distance(p, q);
        if !(length > 0.0 && length.is_finite()) {
            return None;
        }
        let mut u = ((q.0 - p.0) / length, (q.1 - p.1) / length);
        if u.0 < 0.0 || (u.0 == 0.0 && u.1 < 0.0) {
            u = (-u.0, -u.1);
        }
        let n = (-u.1, u.0);
        let (a, b) = (dot(p, u), dot(q, u));
        Some(Band {
            u,
            lo: a.min(b),
            hi: a.max(b),
            at: dot(p, n),
            width,
        })
    }

    /// A rectangle's band: along its longer sides, as wide as its shorter.
    fn of_rectangle(corners: &[(f64, f64); 4]) -> Option<Band> {
        let [a, b, c, d] = *corners;
        let mid = |p: (f64, f64), q: (f64, f64)| ((p.0 + q.0) / 2.0, (p.1 + q.1) / 2.0);
        let (along, across) = (distance(a, b), distance(b, c));
        if along >= across {
            Band::new(mid(a, d), mid(b, c), across)
        } else {
            Band::new(mid(a, b), mid(d, c), along)
        }
    }

    /// Grown by `by` across and by half of it at each end: a stroke `by`
    /// wide round the rectangle it is.
    fn grown(self, by: f64) -> Band {
        Band {
            lo: self.lo - by / 2.0,
            hi: self.hi + by / 2.0,
            width: self.width + by,
            ..self
        }
    }

    /// Lengthened by `by` at each end.
    fn lengthened(self, by: f64) -> Band {
        Band {
            lo: self.lo - by,
            hi: self.hi + by,
            ..self
        }
    }

    /// The unit direction across.
    fn n(&self) -> (f64, f64) {
        (-self.u.1, self.u.0)
    }

    /// The point `s` along and `t` across.
    fn point(&self, s: f64, t: f64) -> (f64, f64) {
        let n = self.n();
        (s * self.u.0 + t * n.0, s * self.u.1 + t * n.1)
    }

    /// The centre line's two ends.
    fn ends(&self) -> ((f64, f64), (f64, f64)) {
        (self.point(self.lo, self.at), self.point(self.hi, self.at))
    }

    /// The centre line's middle.
    fn mid(&self) -> (f64, f64) {
        self.point((self.lo + self.hi) / 2.0, self.at)
    }

    fn length(&self) -> f64 {
        self.hi - self.lo
    }

    /// The four corners.
    fn corners(&self) -> [(f64, f64); 4] {
        let half = self.width / 2.0;
        [
            self.point(self.lo, self.at - half),
            self.point(self.hi, self.at - half),
            self.point(self.hi, self.at + half),
            self.point(self.lo, self.at + half),
        ]
    }

    /// What the rectangular clip `(x0, y0, x1, y1)` leaves of the band: all
    /// of it where every corner is inside, its intersection with the clip
    /// where it runs along an axis, and `None` where nothing is left or a
    /// turned band is cut, which no band describes.
    fn cut(self, (x0, y0, x1, y1): (f64, f64, f64, f64)) -> Option<Band> {
        let inside = |(x, y): (f64, f64)| x0 <= x && x <= x1 && y0 <= y && y <= y1;
        if self.corners().iter().all(|&corner| inside(corner)) {
            return Some(self);
        }
        // An axis-aligned band meets the clip in a rectangle of its own frame.
        if (self.u.0 * self.u.1).abs() > 1e-12 {
            return None;
        }
        let clip = [(x0, y0), (x1, y0), (x1, y1), (x0, y1)];
        let n = self.n();
        let range = |axis: (f64, f64)| {
            clip.iter()
                .map(|&p| dot(p, axis))
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| {
                    (lo.min(v), hi.max(v))
                })
        };
        let (along_lo, along_hi) = range(self.u);
        let (across_lo, across_hi) = range(n);
        let half = self.width / 2.0;
        let (lo, hi) = (self.lo.max(along_lo), self.hi.min(along_hi));
        let (low, high) = (
            (self.at - half).max(across_lo),
            (self.at + half).min(across_hi),
        );
        (lo <= hi && low <= high).then_some(Band {
            lo,
            hi,
            at: (low + high) / 2.0,
            width: high - low,
            ..self
        })
    }

    /// A total order of bands by their numbers, which decides between two
    /// rules equally long whose frame a pair is measured in.
    fn key(&self) -> [f64; 6] {
        [self.u.0, self.u.1, self.lo, self.hi, self.at, self.width]
    }

    /// Whether this band is the one a pair with `other` is measured in: the
    /// longer, or of two equally long the first by [`Band::key`].
    fn leads(&self, other: &Band) -> bool {
        match self.length().total_cmp(&other.length()) {
            core::cmp::Ordering::Greater => true,
            core::cmp::Ordering::Less => false,
            core::cmp::Ordering::Equal => self
                .key()
                .iter()
                .zip(other.key().iter())
                .map(|(a, b)| a.total_cmp(b))
                .find(|order| order.is_ne())
                .is_none_or(core::cmp::Ordering::is_lt),
        }
    }
}

/// Whether two rules abut: parallel to within [`RULE_SLANT`] over the
/// longer's length, their centre lines at most half the wider's width apart
/// across or [`RULE_ACROSS`] where that is less, and meeting within
/// [`RULE_JOIN`] along, overlap included; measured in the frame of the one
/// that leads ([`Band::leads`]), so the answer is the same either way round.
fn abut(a: &Band, b: &Band) -> bool {
    let (lead, other) = if a.leads(b) { (a, b) } else { (b, a) };
    let lean = lead.u.0 * other.u.1 - lead.u.1 * other.u.0;
    if lean.abs() * lead.length().max(other.length()) > RULE_SLANT {
        return false;
    }
    let across = dot(other.mid(), lead.n()) - lead.at;
    let reach = (lead.width.max(other.width) / 2.0).max(RULE_ACROSS);
    if across.is_nan() || across.abs() > reach {
        return false;
    }
    let (p, q) = other.ends();
    let (s, t) = (dot(p, lead.u), dot(q, lead.u));
    s.min(t) <= lead.hi + RULE_JOIN && s.max(t) >= lead.lo - RULE_JOIN
}

/// `blocks` with each set of rules a chain of abutting pairs links merged
/// into one block, standing where its last piece was painted; every other
/// block as it was, in the order painted.
fn merge_rules(blocks: Vec<Drawn>) -> Vec<Drawn> {
    // The rules, and each one's band.
    let rules: Vec<(usize, Band)> = blocks
        .iter()
        .enumerate()
        .filter(|(_, block)| block.flags.contains(VectorFlags::RULE))
        .filter_map(|(at, block)| block.band.map(|band| (at, band)))
        .collect();
    if rules.len() < 2 {
        return blocks;
    }
    let grown = |at: usize| {
        let (x0, y0, x1, y1) = blocks.get(at).map_or((0.0, 0.0, 0.0, 0.0), |b| b.bbox);
        (
            x0 - SWEEP_REACH,
            y0 - SWEEP_REACH,
            x1 + SWEEP_REACH,
            y1 + SWEEP_REACH,
        )
    };
    let mut sets = Sets::new(rules.len());
    // A sweep along `x`: each rule is compared with the rules whose grown
    // boxes start before its own ends, and of those with the ones whose boxes
    // meet its own across.
    let mut order: Vec<usize> = (0..rules.len()).collect();
    order.sort_by(|&a, &b| {
        let (left, right) = (
            rules.get(a).map_or(0.0, |(at, _)| grown(*at).0),
            rules.get(b).map_or(0.0, |(at, _)| grown(*at).0),
        );
        left.total_cmp(&right).then(a.cmp(&b))
    });
    for (k, &first) in order.iter().enumerate() {
        let Some(&(at, band)) = rules.get(first) else {
            continue;
        };
        let reach = grown(at);
        for &second in order.get(k + 1..).unwrap_or_default() {
            let Some(&(other_at, other_band)) = rules.get(second) else {
                continue;
            };
            let other = grown(other_at);
            if other.0 > reach.2 {
                break;
            }
            if other.1 > reach.3 || other.3 < reach.1 {
                continue;
            }
            if sets.find(first) != sets.find(second) && abut(&band, &other_band) {
                sets.join(first, second);
            }
        }
    }
    // Each set's members, in the order painted, under the rule that is
    // its root.
    let mut members: std::collections::BTreeMap<usize, Vec<usize>> = Default::default();
    for (rule, (at, _)) in rules.iter().enumerate() {
        members.entry(sets.find(rule)).or_default().push(*at);
    }
    // Where each block goes: a set at its last piece, its other pieces
    // nowhere.
    let mut merged: std::collections::BTreeMap<usize, Drawn> = Default::default();
    let mut gone = vec![false; blocks.len()];
    for pieces in members.values() {
        let Some(&last) = pieces.last() else {
            continue;
        };
        if pieces.len() < 2 {
            continue;
        }
        let drawn: Vec<&Drawn> = pieces.iter().filter_map(|at| blocks.get(*at)).collect();
        if let Some(joined) = joined(&drawn) {
            for at in pieces {
                if let Some(slot) = gone.get_mut(*at) {
                    *slot = true;
                }
            }
            merged.insert(last, joined);
        }
    }
    blocks
        .into_iter()
        .enumerate()
        .filter_map(|(at, block)| match merged.remove(&at) {
            Some(joined) => Some(joined),
            None if gone.get(at).copied().unwrap_or(false) => None,
            None => Some(block),
        })
        .collect()
}

/// Rules that abut, merged into one block: its box the union of theirs, its
/// centre line their union along the leading rule's direction, its width the
/// wider; filled, stroked or of unknown clip where a piece is, a rectangle
/// or an artifact where every piece is; and painted when its last piece
/// was.
fn joined(pieces: &[&Drawn]) -> Option<Drawn> {
    let bands: Vec<Band> = pieces.iter().filter_map(|piece| piece.band).collect();
    let lead = *bands
        .iter()
        .reduce(|lead, band| if band.leads(lead) { band } else { lead })?;
    let n = lead.n();
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    let (mut low, mut high, mut width) = (f64::INFINITY, f64::NEG_INFINITY, 0.0f64);
    for band in &bands {
        let (p, q) = band.ends();
        for along in [dot(p, lead.u), dot(q, lead.u)] {
            lo = lo.min(along);
            hi = hi.max(along);
        }
        let across = dot(band.mid(), n);
        low = low.min(across - band.width / 2.0);
        high = high.max(across + band.width / 2.0);
        width = width.max(band.width);
    }
    let first = pieces.first()?;
    let mut bbox = first.bbox;
    let mut any = VectorFlags::default();
    let mut every = first.flags;
    let mut shown = 0u32;
    for piece in pieces {
        bbox = (
            bbox.0.min(piece.bbox.0),
            bbox.1.min(piece.bbox.1),
            bbox.2.max(piece.bbox.2),
            bbox.3.max(piece.bbox.3),
        );
        any.insert(piece.flags);
        every = every.both(piece.flags);
        shown = shown.max(piece.shown);
    }
    let mut flags = VectorFlags::RULE;
    for flag in [
        VectorFlags::FILLED,
        VectorFlags::STROKED,
        VectorFlags::CLIP_UNKNOWN,
    ] {
        if any.contains(flag) {
            flags.insert(flag);
        }
    }
    for flag in [VectorFlags::RECTANGLE, VectorFlags::ARTIFACT] {
        if every.contains(flag) {
            flags.insert(flag);
        }
    }
    Some(Drawn {
        bbox,
        flags,
        band: Some(Band {
            lo,
            hi,
            at: (low + high) / 2.0,
            width,
            ..lead
        }),
        shown,
    })
}

/// Disjoint sets of rules, each named by a root, for the merging.
struct Sets {
    parent: Vec<usize>,
}

impl Sets {
    fn new(count: usize) -> Sets {
        Sets {
            parent: (0..count).collect(),
        }
    }

    /// The root of `at`'s set, the path to it halved on the way.
    fn find(&mut self, mut at: usize) -> usize {
        while let Some(&parent) = self.parent.get(at) {
            if parent == at {
                break;
            }
            let grand = self.parent.get(parent).copied().unwrap_or(parent);
            if let Some(slot) = self.parent.get_mut(at) {
                *slot = grand;
            }
            at = grand;
        }
        at
    }

    /// The two sets as one, under the smaller root, so a set's root does not
    /// depend on the order its pairs were joined in.
    fn join(&mut self, a: usize, b: usize) {
        let (a, b) = (self.find(a), self.find(b));
        let (root, child) = (a.min(b), a.max(b));
        if let Some(slot) = self.parent.get_mut(child) {
            *slot = root;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tinker_pdf_content::Matrix;

    fn paint() -> Paint {
        Paint {
            clip: Clip::Open,
            shown: 0,
            artifact: false,
        }
    }

    fn polygon(points: &[(f64, f64)], close: bool) -> Vec<PathSegment> {
        let mut path: Vec<PathSegment> = points
            .iter()
            .enumerate()
            .map(|(at, &(x, y))| {
                if at == 0 {
                    PathSegment::MoveTo { x, y }
                } else {
                    PathSegment::LineTo { x, y }
                }
            })
            .collect();
        if close {
            path.push(PathSegment::Close);
        }
        path
    }

    fn rect(x: f64, y: f64, w: f64, h: f64) -> Vec<PathSegment> {
        polygon(&[(x, y), (x + w, y), (x + w, y + h), (x, y + h)], true)
    }

    fn state(width: f64) -> GraphicsState {
        let mut state = GraphicsState::new(Matrix::IDENTITY);
        state.line_width = width;
        state
    }

    fn blocks(painted: Painted) -> Vec<VectorBlock> {
        let (blocks, warnings) = painted.into_blocks(&TextPage::default());
        assert!(warnings.is_empty(), "{warnings:?}");
        blocks
    }

    /// A rectangle is one at any turn and closed or not where it is filled;
    /// stroked, only where it is closed, since an open one draws three
    /// sides; a parallelogram and a trapezoid are none, and neither is a
    /// rectangle with a side shorter than a thousandth of a point.
    #[test]
    fn a_rectangle_at_any_turn_is_one() {
        let (c, s) = (0.6f64, 0.8f64);
        let turned = [
            (100.0, 100.0),
            (100.0 + 50.0 * c, 100.0 + 50.0 * s),
            (100.0 + 50.0 * c - 10.0 * s, 100.0 + 50.0 * s + 10.0 * c),
            (100.0 - 10.0 * s, 100.0 + 10.0 * c),
        ];
        assert!(matches!(
            shape(&polygon(&turned, true)),
            Shape::Rectangle(_, true)
        ));
        assert!(matches!(
            shape(&polygon(&turned, false)),
            Shape::Rectangle(_, false)
        ));
        let mut back = turned.to_vec();
        back.push(turned[0]);
        assert!(matches!(
            shape(&polygon(&back, false)),
            Shape::Rectangle(_, true)
        ));
        let parallelogram = [(0.0, 0.0), (50.0, 0.0), (60.0, 10.0), (10.0, 10.0)];
        assert_eq!(shape(&polygon(&parallelogram, true)), Shape::Other);
        let trapezoid = [(0.0, 0.0), (50.0, 0.0), (40.0, 10.0), (10.0, 10.0)];
        assert_eq!(shape(&polygon(&trapezoid, true)), Shape::Other);
        let flat = [(0.0, 0.0), (50.0, 0.0), (50.0, 0.0005), (0.0, 0.0005)];
        assert!(!matches!(
            shape(&polygon(&flat, true)),
            Shape::Rectangle(..)
        ));

        let filled = Drawn::of(&polygon(&turned, false), true, None, paint());
        let flags = filled.map(|block| block.flags);
        assert_eq!(
            flags,
            Some(VectorFlags::FILLED.union(VectorFlags::RECTANGLE))
        );
        let open = Drawn::of(
            &polygon(&turned, false),
            false,
            Some(Stroke::of(&state(1.0))),
            paint(),
        );
        assert_eq!(open.map(|block| block.flags), Some(VectorFlags::STROKED));
    }

    /// Straight segments on one line are a rule's centre line, back and
    /// forth included, and a bent line or a dot is no straight segment.
    #[test]
    fn a_straight_segment_is_its_two_ends() {
        let there_and_back = polygon(&[(10.0, 10.0), (60.0, 10.0), (30.0, 10.0)], false);
        assert_eq!(
            shape(&there_and_back),
            Shape::Straight((10.0, 10.0), (60.0, 10.0))
        );
        let bent = polygon(&[(10.0, 10.0), (60.0, 10.0), (90.0, 11.0)], false);
        assert_eq!(shape(&bent), Shape::Other);
        let dot = polygon(&[(10.0, 10.0), (10.0, 10.0)], false);
        assert_eq!(shape(&dot), Shape::Other);
    }

    /// A fill followed at once by a stroke of the same segments is one block
    /// flagged both, its box grown by the stroke; a stroke of other segments,
    /// or of the same after another call, is a block of its own.
    #[test]
    fn a_fill_and_a_stroke_of_the_same_segments_are_one_block() {
        let square = rect(10.0, 10.0, 20.0, 20.0);
        let both = VectorFlags::FILLED
            .union(VectorFlags::STROKED)
            .union(VectorFlags::RECTANGLE);

        let mut painted = Painted::default();
        painted.fill(&square, paint());
        painted.stroke(&square, &state(2.0), paint());
        let found = blocks(painted);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].flags, both);
        assert_eq!(found[0].bbox, (9.0, 9.0, 31.0, 31.0));

        let mut painted = Painted::default();
        painted.fill(&square, paint());
        painted.stroke(&rect(10.0, 10.0, 20.0, 21.0), &state(2.0), paint());
        assert_eq!(blocks(painted).len(), 2);

        let mut painted = Painted::default();
        painted.fill(&square, paint());
        painted.flush();
        painted.stroke(&square, &state(2.0), paint());
        let found = blocks(painted);
        assert_eq!(found.len(), 2);
        assert_eq!(
            found[0].flags,
            VectorFlags::FILLED.union(VectorFlags::RECTANGLE)
        );
        assert_eq!(
            found[1].flags,
            VectorFlags::STROKED.union(VectorFlags::RECTANGLE)
        );
    }

    /// A block under a rectangular clip is cut to it, one the clip leaves
    /// nothing of is not kept, and one under a clip that is no rectangle is
    /// kept whole and says so.
    #[test]
    fn a_block_is_cut_to_the_clip_in_force() {
        let mut painted = Painted::default();
        let clipped = |clip| Paint { clip, ..paint() };
        // Ten points thick, so no rule, which would merge with the other.
        let path = rect(0.0, 0.0, 100.0, 10.0);
        painted.fill(&path, clipped(Clip::Rect(50.0, -10.0, 200.0, 20.0)));
        painted.fill(&path, clipped(Clip::Rect(150.0, -10.0, 200.0, 20.0)));
        painted.fill(&path, clipped(Clip::Shaped));
        painted.flush();
        let found = blocks(painted);
        let filled = VectorFlags::FILLED.union(VectorFlags::RECTANGLE);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].bbox, (50.0, 0.0, 100.0, 10.0));
        assert_eq!(found[0].flags, filled);
        assert_eq!(found[1].bbox, (0.0, 0.0, 100.0, 10.0));
        assert_eq!(found[1].flags, filled.union(VectorFlags::CLIP_UNKNOWN));
    }

    /// Which rules merge does not depend on the order they were drawn in:
    /// every order of a set of rules — three end to end, one past the reach,
    /// two a point apart across, a turned pair and a long rule leaning a
    /// point over its length — merges into the same blocks.
    #[test]
    fn rules_merge_whatever_order_they_are_drawn_in() {
        let (c, s) = (0.8f64, 0.6f64);
        let turned = |from: f64, to: f64| {
            polygon(
                &[
                    (300.0 + from * c, 300.0 + from * s),
                    (300.0 + to * c, 300.0 + to * s),
                ],
                false,
            )
        };
        let rules: Vec<(Vec<PathSegment>, bool)> = vec![
            (polygon(&[(0.0, 10.0), (50.0, 10.0)], false), true),
            (polygon(&[(50.5, 10.0), (100.0, 10.0)], false), true),
            (rect(101.0, 9.75, 50.0, 0.5), false),
            (polygon(&[(153.0, 10.0), (200.0, 10.0)], false), true),
            (polygon(&[(0.0, 20.0), (50.0, 20.0)], false), true),
            (polygon(&[(0.0, 21.0), (50.0, 21.0)], false), true),
            (turned(0.0, 40.0), true),
            (turned(40.5, 80.0), true),
            (polygon(&[(0.0, 40.0), (100.0, 41.0)], false), true),
            (polygon(&[(100.5, 41.0), (150.0, 41.0)], false), true),
        ];
        let merged = |order: &[usize]| {
            let mut painted = Painted::default();
            for &at in order {
                let (path, stroked) = &rules[at];
                if *stroked {
                    painted.stroke(path, &state(0.5), paint());
                } else {
                    painted.fill(path, paint());
                }
            }
            let mut found: Vec<(u64, u64, u64, u64, VectorFlags)> = blocks(painted)
                .iter()
                .map(|b| {
                    let (x0, y0, x1, y1) = b.bbox;
                    (
                        x0.to_bits(),
                        y0.to_bits(),
                        x1.to_bits(),
                        y1.to_bits(),
                        b.flags,
                    )
                })
                .collect();
            found.sort_by_key(|&(x0, y0, x1, y1, _)| (y0, x0, x1, y1));
            found
        };
        let forward: Vec<usize> = (0..rules.len()).collect();
        let first = merged(&forward);
        // The three end to end are one; the one two points on, the two a
        // point apart across and the leaning pair are their own; the turned
        // pair is one.
        assert_eq!(first.len(), 7, "{first:?}");
        let mut order = forward.clone();
        for round in 0..24 {
            order.rotate_left(round % 5 + 1);
            order.swap(round % rules.len(), (round * 7 + 3) % rules.len());
            assert_eq!(merged(&order), first, "{order:?}");
        }
        let backward: Vec<usize> = (0..rules.len()).rev().collect();
        assert_eq!(merged(&backward), first);
    }
}
