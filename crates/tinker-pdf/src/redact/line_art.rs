//! The paths a stream paints and clips to, and the shadings it paints: which of them stand
//! under the rectangles of a redaction, and what becomes of those.
//!
//! A path is one thing, whatever it is made of, and stays or goes whole. It is judged at the
//! operator that ends it (8.5.3), so a stream some of whose paths go is gone over twice:
//! once to find which, and once to write it without them ([`Paths`]).
//!
//! # Where a path is
//!
//! A path is measured as it is painted ([`Painted`]): a fill where its rule has it, and a
//! stroke as wide as its pen, with its joins and its caps. A line is measured as if it had
//! no dashes. Nothing is collected: every piece of a stroke and every chord of a curve is
//! looked at and let go, so a path of a million segments costs their time and no more.
//!
//! A clip is known by a box that it is in, and a shading that `sh` paints is as large as
//! that and its own `/BBox` let it be.
//!
//! # What goes with a path
//!
//! Its operators, the one that paints it among them. A path that is a clip as well
//! (8.5.4) stays one, painting nothing, unless the rectangles cover that whole: what is
//! painted through such a clip is seen under them alone, and through the empty one that is
//! written in its place nowhere. A clip that is one box along the axes of the page stays.

use tinker_pdf_content::{filter::Edits, MAX_PATH_SEGMENTS};
use tinker_pdf_content::{LineCap, LineJoin, Matrix, Operation, PathSegment, Token};
use tinker_pdf_cos::{Dict, DocumentEditor, Name, Rect, Resolve};

use super::marked::Fate;
use super::state::Parts;
use super::{Cutter, LineArtMode};
use crate::analysis::path_box;
use crate::content_filter::{
    bounds_of, constructs, corners, ends_path, inverse, meet, paints_path, Bounds,
};

/// How much of a rectangle, in points, is not asked for on each side: what reaches no
/// further than that into one only touches it, and what is no further than that beside
/// one is covered by it.
pub(super) const SLIVER: f64 = 0.001;

/// How far a chord may be from its curve, in points, where [`MOST_CHORDS`] are enough.
const FLATNESS: f64 = 0.01;

/// The most chords one curve is.
const MOST_CHORDS: u32 = 512;

/// How far off a point can be for what is worked out of two of them to be a number.
const FARTHEST: f64 = 1e60;

type Point = (f64, f64);

/// What becomes of a path, or of a shading that is painted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Goes {
    /// It stays as it is.
    Nowhere,
    /// What is painted goes, and the clip it is stays.
    Paint,
    /// All of it goes.
    Whole,
}

/// The paths a stream ends and the shadings it paints, in their order, and what becomes of
/// each: found in one pass over it and done in the next.
#[derive(Default)]
pub(super) struct Paths {
    goes: Vec<Goes>,
    /// Whether they are those of a pass before.
    is_known: bool,
    /// Which of them is at hand.
    next: usize,
    /// How many stay that a rectangle touches.
    pub(super) left: usize,
    /// How many there are that could not be measured.
    pub(super) unmeasured: usize,
}

impl Paths {
    /// These, for the pass over the stream that does it, where any goes.
    pub(super) fn found(self) -> Option<Paths> {
        let goes = self.goes.iter().any(|goes| *goes != Goes::Nowhere);
        goes.then_some(Paths {
            is_known: true,
            next: 0,
            ..self
        })
    }

    /// What is done with the one at hand.
    fn at_hand(&self) -> Goes {
        let known = self.goes.get(self.next).filter(|_| self.is_known);
        known.copied().unwrap_or(Goes::Nowhere)
    }

    /// Goes on past the one at hand, and says what is done with it.
    fn pass(&mut self) -> Goes {
        let goes = self.at_hand();
        self.next += 1;
        goes
    }
}

/// The path under construction, as the renderer has it (8.5.2).
#[derive(Default)]
pub(super) struct Drawing {
    path: Vec<PathSegment>,
    /// The current point, and where the subpath begins. A path that is over leaves both.
    at: Point,
    begins: Point,
    /// Whether it is to be a clip, by the even-odd rule or the other (8.5.4).
    clips: Option<bool>,
}

impl Drawing {
    /// The path under construction is over, and is neither painted nor a clip.
    pub(super) fn lets_go(&mut self) {
        self.path.clear();
        self.clips = None;
    }

    /// Adds what `operation` does, which has its operands ([`constructs`]), under `ctm`.
    fn add(&mut self, operation: &Operation<'_>, ctm: &Matrix) {
        let operands = operation.operands;
        let number = |back: usize| {
            let at = operands.len().checked_sub(back + 1);
            match at.and_then(|at| operands.get(at)) {
                Some(Token::Number(value)) => *value,
                _ => 0.0,
            }
        };
        let point = |back: usize| ctm.apply(number(back + 1), number(back));
        let curve = |(x1, y1): Point, (x2, y2): Point, (x3, y3): Point| PathSegment::CurveTo {
            x1,
            y1,
            x2,
            y2,
            x3,
            y3,
        };
        let line = |(x, y): Point| PathSegment::LineTo { x, y };
        let mut add = |segments: &[PathSegment]| {
            // As many as the renderer holds.
            let room = MAX_PATH_SEGMENTS.saturating_sub(self.path.len());
            self.path.extend(segments.iter().take(room));
        };
        let end = point(0);
        match operation.operator {
            b"m" => {
                let (x, y) = end;
                add(&[PathSegment::MoveTo { x, y }]);
                (self.at, self.begins) = (end, end);
            }
            b"l" => {
                add(&[line(end)]);
                self.at = end;
            }
            b"c" => {
                add(&[curve(point(4), point(2), end)]);
                self.at = end;
            }
            b"v" => {
                add(&[curve(self.at, point(2), end)]);
                self.at = end;
            }
            b"y" => {
                add(&[curve(point(2), end, end)]);
                self.at = end;
            }
            b"h" => {
                add(&[PathSegment::Close]);
                self.at = self.begins;
            }
            _ => {
                let (x, y) = (number(3), number(2));
                let (x1, y1) = (x + number(1), y + number(0));
                let from = ctm.apply(x, y);
                add(&[
                    PathSegment::MoveTo {
                        x: from.0,
                        y: from.1,
                    },
                    line(ctm.apply(x1, y)),
                    line(ctm.apply(x1, y1)),
                    line(ctm.apply(x, y1)),
                    PathSegment::Close,
                ]);
                (self.at, self.begins) = (from, from);
            }
        }
    }
}

/// Whether `path` is one box along the axes.
fn is_box(path: &[PathSegment]) -> bool {
    use PathSegment::{Close, LineTo, MoveTo};
    let [MoveTo { x: x0, y: y0 }, LineTo { x: x1, y: y1 }, LineTo { x: x2, y: y2 }, LineTo { x: x3, y: y3 }, Close] =
        path
    else {
        return false;
    };
    let sides = [(x1 - x0, y1 - y0), (x2 - x1, y2 - y1), (x3 - x2, y3 - y2)];
    let [across, up, back] = sides.map(|(x, y)| (x == 0.0, y == 0.0));
    let turns = |one: (bool, bool), next: (bool, bool)| (one.0 && next.1) || (one.1 && next.0);
    turns(across, up) && turns(up, back)
}

impl Cutter<'_> {
    /// Follows `operation` where it makes a path, ends one or paints a shading, and has it
    /// go where that does. Whether what stands for it is said.
    pub(super) fn draws(&mut self, operation: &Operation<'_>, edits: &mut Edits) -> bool {
        let operator = operation.operator;
        match operator {
            b"sh" => {
                let Some(Token::Name(shading)) = operation.operands.last() else {
                    return false;
                };
                if !self.paths.is_known {
                    let goes = self.judge_shading(shading);
                    self.paths.goes.push(goes);
                }
                if self.paths.pass() == Goes::Nowhere {
                    self.marks.came(Fate::STAYS);
                    return false;
                }
                self.marks.came(Fate::LOST);
                self.report.paths += 1;
                edits.remove();
                return true;
            }
            b"m" | b"l" | b"c" | b"v" | b"y" | b"h" | b"re" => {
                if constructs(operation) {
                    self.drawing.add(operation, &self.pen.ctm.of_content());
                }
            }
            b"W" | b"W*" => self.drawing.clips = Some(operator == b"W*"),
            _ if ends_path(operator) => return self.end_path(operator, edits),
            _ => return false,
        }
        let goes = self.paths.at_hand() == Goes::Whole;
        if goes {
            edits.remove();
        }
        goes
    }

    /// The path is over with `operator`, which paints it or does not.
    fn end_path(&mut self, operator: &[u8], edits: &mut Edits) -> bool {
        let path = std::mem::take(&mut self.drawing.path);
        let clips = self.drawing.clips.take();
        if !self.paths.is_known {
            let goes = self.judge_path(operator, &path, clips);
            self.paths.goes.push(goes);
        }
        if clips.is_some() {
            let own = path_box(&path).map(Bounds::from);
            let clip = self.pen.clip.zip(own);
            self.pen.clip = clip.and_then(|(clip, own)| meet(clip, own));
        }
        let goes = self.paths.pass();
        if paints_path(operator) {
            let is_left = goes == Goes::Nowhere;
            self.marks
                .came(if is_left { Fate::STAYS } else { Fate::LOST });
        }
        match goes {
            Goes::Nowhere => return false,
            Goes::Paint => edits.write(&[], b"n"),
            Goes::Whole => {
                edits.remove();
                if clips.is_some() {
                    self.clips_all(edits);
                }
            }
        }
        self.report.paths += 1;
        true
    }

    /// Writes a clip that lets nothing be seen.
    pub(super) fn clips_all(&self, edits: &mut Edits) {
        let [x, y] = self.nowhere().map(Token::Number);
        let none = Token::Number(0.0);
        edits.write(&[x, y, none.clone(), none], b"re");
        edits.write(&[], b"W");
        edits.write(&[], b"n");
    }

    /// A point under a rectangle, for a clip that lets nothing be seen: where one that has
    /// no size is a dot to a renderer, it is one there.
    fn nowhere(&self) -> [f64; 2] {
        let area = self.frame.line_art().first().copied();
        let [x0, y0, x1, y1] = area.unwrap_or_default();
        let back = inverse(&self.pen.ctm.of_content());
        let point = back.map(|back| back.apply((x0 + x1) / 2.0, (y0 + y1) / 2.0));
        let (x, y) = point.unwrap_or_default();
        [x, y].map(|at| if at.is_finite() { at } else { 0.0 })
    }

    /// What becomes of `path`, which `operator` ends, and which is a clip then by the rule
    /// that `clips` says.
    fn judge_path(&mut self, operator: &[u8], path: &[PathSegment], clips: Option<bool>) -> Goes {
        if self.keeps_line_art() {
            return Goes::Nowhere;
        }
        let as_fill = |evenly: bool| Painted {
            path,
            fill: Some(evenly),
            stroke: None,
        };
        // One that is covered whole takes the clip with it, but for a box, which says no
        // more than where the page is divided.
        let clip = clips.filter(|_| !is_box(path)).map(|evenly| {
            let stands = self.stands(&as_fill(evenly), || None);
            (
                stands,
                stands == Stands::Covered || stands == Stands::Unmeasured,
            )
        });
        if operator == b"n" {
            // Nothing is painted, so nothing is seen of what is no clip either.
            let (stands, goes) = clip.unwrap_or_else(|| {
                let stands = match clips {
                    Some(_) => Stands::Apart,
                    None => self.stands(&as_fill(false), || None),
                };
                (stands, stands != Stands::Apart)
            });
            self.paths.unmeasured += usize::from(stands == Stands::Unmeasured);
            return if goes { Goes::Whole } else { Goes::Nowhere };
        }
        let clip = clip.is_some_and(|(_, goes)| goes);
        let is_stroked = matches!(operator, b"S" | b"s" | b"B" | b"B*" | b"b" | b"b*");
        let is_filled = !matches!(operator, b"S" | b"s");
        // 8.5.3.1: these close the path first.
        let mut closed;
        let path = if matches!(operator, b"s" | b"b" | b"b*") {
            closed = path.to_vec();
            closed.push(PathSegment::Close);
            &closed
        } else {
            path
        };
        if is_stroked {
            self.reads(Parts::NIB);
        }
        let painted = Painted {
            path,
            fill: is_filled.then(|| operator.ends_with(b"*")),
            stroke: is_stroked.then(|| (self.pen.nib, self.pen.ctm.of_content())),
        };
        match (self.goes(&painted), clips) {
            (false, _) => Goes::Nowhere,
            (true, Some(_)) if !clip => Goes::Paint,
            (true, _) => Goes::Whole,
        }
    }

    /// What becomes of what `sh` paints with `shading` (8.7.4.2): all that the clip lets be
    /// seen, as far as its own box has it.
    fn judge_shading(&mut self, shading: &[u8]) -> Goes {
        if self.keeps_line_art() {
            return Goes::Nowhere;
        }
        if self.frame.covers_all() {
            return Goes::Whole;
        }
        self.reads(Parts::CLIP);
        let ctm = self.pen.ctm.of_content();
        let own = (self.scope.shading_box)(shading).and_then(|Rect { x0, y0, x1, y1 }| {
            let corners = corners([x0, y0, x1, y1]);
            bounds_of(corners.map(|(x, y)| ctm.apply(x, y)))
        });
        let seen = match own {
            Some(own) => self.pen.clip.and_then(|clip| meet(clip, own)),
            None => self.pen.clip,
        };
        let Some(seen) = seen else {
            return Goes::Nowhere;
        };
        let [from, right, across, up] = corners(seen);
        let line = |(x, y): Point| PathSegment::LineTo { x, y };
        let begins = PathSegment::MoveTo {
            x: from.0,
            y: from.1,
        };
        let painted = Painted {
            path: &[
                begins,
                line(right),
                line(across),
                line(up),
                PathSegment::Close,
            ],
            fill: Some(false),
            stroke: None,
        };
        if self.goes(&painted) {
            Goes::Whole
        } else {
            Goes::Nowhere
        }
    }

    /// Whether no path is looked at here.
    fn keeps_line_art(&mut self) -> bool {
        self.reads(Parts::ART);
        self.pen.art == LineArtMode::Keep || self.frame.is_empty()
    }

    /// Where `painted` stands among the rectangles, seen through a clip that is in the box
    /// `clip`: under them, wherever it is, where they have no end.
    fn stands(&self, painted: &Painted<'_>, clip: impl FnOnce() -> Option<Bounds>) -> Stands {
        match self.frame.covers_all() {
            true => Stands::Covered,
            false => painted.stands(self.frame.line_art(), clip),
        }
    }

    /// Whether what is painted goes, by the mode in force.
    fn goes(&mut self, painted: &Painted<'_>) -> bool {
        let is_touching = self.pen.art == LineArtMode::Touched;
        let mut asked = false;
        let clip = || {
            asked = true;
            self.pen.clip
        };
        // A path that is touched goes whatever is seen of it.
        let stands = match is_touching {
            true => self.stands(painted, || None),
            false => self.stands(painted, clip),
        };
        if asked {
            self.reads(Parts::CLIP);
        }
        match stands {
            Stands::Apart => return false,
            Stands::Partly if !is_touching => {
                self.paths.left += 1;
                return false;
            }
            Stands::Partly | Stands::Covered => {}
            Stands::Unmeasured => self.paths.unmeasured += 1,
        }
        true
    }
}

/// The width, the cap, the join and the miter limit that the graphics state `name` of
/// `scope` sets (8.4.5).
pub(super) fn nib_of_state(editor: &DocumentEditor, scope: &Dict, name: &[u8]) -> [Option<f64>; 4] {
    let states = Resolve::resolve_key(editor, scope, Name::EXT_G_STATE);
    let state = states.as_dict().map(|states| {
        let named = editor.intern(name);
        Resolve::resolve_key(editor, states, named)
    });
    let state = state.as_ref().and_then(|state| state.as_dict());
    [b"LW", b"LC", b"LJ", b"ML"].map(|key| {
        let value = Resolve::resolve_key(editor, state?, editor.intern(key));
        value.as_number()
    })
}

/// The box that the shading `name` of `scope` is painted in, where it has one (8.7.4.3).
pub(super) fn shading_box(editor: &DocumentEditor, scope: &Dict, name: &[u8]) -> Option<Rect> {
    let shadings = Resolve::resolve_key(editor, scope, editor.intern(b"Shading"));
    let shading = Resolve::resolve_key(editor, shadings.as_dict()?, editor.intern(name));
    Rect::read(editor, shading.as_dict()?, editor.intern(b"BBox"))
}

/// The pen a path is stroked with (8.4.3).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Nib {
    pub(super) width: f64,
    pub(super) cap: LineCap,
    pub(super) join: LineJoin,
    pub(super) miter_limit: f64,
}

impl Default for Nib {
    /// Table 52's.
    fn default() -> Nib {
        Nib {
            width: 1.0,
            cap: LineCap::Butt,
            join: LineJoin::Miter,
            miter_limit: 10.0,
        }
    }
}

impl Nib {
    /// How far from its line it paints at most, as the space it is held in measures.
    fn reach(&self) -> f64 {
        let miter = match self.join {
            LineJoin::Miter => self.miter_limit,
            _ => 1.0,
        };
        // A square cap ends in its corners.
        self.width / 2.0 * miter.max(std::f64::consts::SQRT_2)
    }
}

/// A path and what is painted of it, in the space of the rectangles.
struct Painted<'a> {
    path: &'a [PathSegment],
    /// Whether it is filled, and by the even-odd rule.
    fill: Option<bool>,
    /// The pen it is stroked with, and the space that is held in.
    stroke: Option<(Nib, Matrix)>,
}

/// Where what is painted stands among rectangles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stands {
    /// Under none of them.
    Apart,
    /// Under some, and seen beside them.
    Partly,
    /// Under them with all that is seen of it.
    Covered,
    /// Nothing says: it begins at no point, or goes to one that is too far to tell.
    Unmeasured,
}

impl Painted<'_> {
    /// Where it stands among `areas`, seen through a clip that is in the box `clip`.
    ///
    /// All of it is asked for first, whatever the clip shows, and that only then: a path
    /// that is under the rectangles altogether is covered where nothing shows it either.
    fn stands(&self, areas: &[Bounds], clip: impl FnOnce() -> Option<Bounds>) -> Stands {
        let Some(own) = self.within() else {
            return Stands::Apart;
        };
        // 8.5.2.1: a path begins with an `m` or an `re`. Where a renderer has one that
        // does not begin is its own affair.
        let begins = matches!(self.path.first(), Some(PathSegment::MoveTo { .. }));
        if !begins || !is_told(self.path) || !corners(own).iter().all(is_near) {
            return Stands::Unmeasured;
        }
        let near: Vec<Bounds> = areas
            .iter()
            .filter_map(|area| meet(own, inset(*area)))
            .collect();
        if !near.iter().any(|area| self.reaches(*area)) {
            return Stands::Apart;
        }
        if !self.is_seen_beside(own, &near) {
            return Stands::Covered;
        }
        let Some(shown) = clip().and_then(|clip| meet(own, clip)) else {
            return Stands::Partly;
        };
        let mut under = near.iter().filter_map(|area| meet(shown, *area));
        match under.any(|part| self.reaches(part)) && !self.is_seen_beside(shown, &near) {
            true => Stands::Covered,
            false => Stands::Partly,
        }
    }

    /// A box that all it paints is in.
    fn within(&self) -> Option<Bounds> {
        let [x0, y0, x1, y1] = path_box(self.path)?.into();
        let pen = self
            .stroke
            .map_or(0.0, |(nib, space)| nib.reach() * stretch(&space));
        // A line without a width has some here.
        let far = pen + SLIVER;
        Some([x0 - far, y0 - far, x1 + far, y1 + far])
    }

    /// Whether any of it is in `shown` and in none of `areas`.
    fn is_seen_beside(&self, shown: Bounds, areas: &[Bounds]) -> bool {
        // What is left to look at, and how many of the rectangles it is known to be beside.
        let mut left = vec![(shown, 0)];
        while let Some((part, beside)) = left.pop() {
            let mut rest = areas.iter().enumerate().skip(beside);
            let over = rest.find_map(|(at, [x0, y0, x1, y1])| {
                // Two slivers past what is asked for of it.
                let by = 2.0 * SLIVER;
                let area = [x0 - by, y0 - by, x1 + by, y1 + by];
                let is_over = part[0] < area[2] && area[0] < part[2];
                (is_over && part[1] < area[3] && area[1] < part[3]).then_some((at, area))
            });
            let Some((at, area)) = over else {
                if self.reaches(part) {
                    return true;
                }
                continue;
            };
            // Below it, above it, and between those on either side.
            let (low, high) = (part[1].max(area[1]), part[3].min(area[3]));
            let parts = [
                [part[0], part[1], part[2], low],
                [part[0], high, part[2], part[3]],
                [part[0], low, area[0], high],
                [area[2], low, part[2], high],
            ];
            let has_some = |part: &Bounds| part[0] < part[2] && part[1] < part[3];
            left.extend(
                parts
                    .into_iter()
                    .filter(has_some)
                    .map(|part| (part, at + 1)),
            );
        }
        false
    }

    /// Whether any of it is in `area`.
    fn reaches(&self, area: Bounds) -> bool {
        // One that is a line, or a point, has a side to be told from what is beside it.
        let side = |low: f64, high: f64| ((SLIVER / 4.0 - (high - low)) / 2.0).max(0.0);
        let (x, y) = (side(area[0], area[2]), side(area[1], area[3]));
        let area = [area[0] - x, area[1] - y, area[2] + x, area[3] + y];
        let is_filled = |evenly: bool| self.fills(evenly, area);
        let is_stroked = |(nib, space): (Nib, Matrix)| self.strokes(&nib, &space, area);
        self.fill.is_some_and(is_filled) || self.stroke.is_some_and(is_stroked)
    }

    /// Whether the fill is in `area`: an edge of it is, or else it holds all of that or
    /// none of it, as the middle says.
    fn fills(&self, evenly: bool, area: Bounds) -> bool {
        let middle = ((area[0] + area[2]) / 2.0, (area[1] + area[3]) / 2.0);
        let (mut winding, mut crossings) = (0i64, 0u64);
        let mut edge = |from: Point, to: Point| {
            if from == to {
                return false;
            }
            if over(&[from, to], &corners(area)) {
                return true;
            }
            // 8.5.3.3.2: what a ray to the right of the middle crosses.
            if (from.1 <= middle.1) != (to.1 <= middle.1) {
                let along = (middle.1 - from.1) / (to.1 - from.1);
                if from.0 + along * (to.0 - from.0) > middle.0 {
                    winding += if from.1 <= to.1 { 1 } else { -1 };
                    crossings += 1;
                }
            }
            false
        };
        let mut ends = ((0.0, 0.0), (0.0, 0.0));
        let is_entered = walk(self.path, area, |step| match step {
            Step::Begins(at) => {
                ends = (at, at);
                false
            }
            Step::Line(from, to) => {
                ends.1 = to;
                edge(from, to)
            }
            // 8.5.3.3.1: every subpath is closed to be filled.
            Step::Ends(_) => edge(ends.1, ends.0),
        });
        is_entered
            || match evenly {
                true => crossings % 2 == 1,
                false => winding != 0,
            }
    }

    /// Whether the stroke is in `area`.
    fn strokes(&self, nib: &Nib, space: &Matrix, area: Bounds) -> bool {
        let reach = nib.reach();
        let far = reach * stretch(space);
        // 8.4.3.2: a pen of no width draws the thinnest line there is.
        let is_held = |back: &Matrix| nib.width > 0.0 && stretch(back) < FARTHEST;
        let back = inverse(space).filter(is_held);
        let Some(back) = back else {
            let area_of = corners(area);
            let is_met = |step| matches!(step, Step::Line(from, to) if over(&[from, to], &area_of));
            return walk(self.path, area, is_met);
        };
        let target = corners(area).map(|(x, y)| back.apply(x, y));
        let Some([x0, y0, x1, y1]) = bounds_of(target) else {
            return false;
        };
        let held = Held {
            nib,
            half: nib.width / 2.0,
            target,
            near: [x0 - reach, y0 - reach, x1 + reach, y1 + reach],
        };
        let near = [area[0] - far, area[1] - far, area[2] + far, area[3] + far];
        // The ways the first line of the subpath and the last one go.
        let mut ways: Option<(Point, Point)> = None;
        let mut ends = ((0.0, 0.0), (0.0, 0.0));
        walk(self.path, near, |step| match step {
            Step::Begins(at) => {
                let at = back.apply(at.0, at.1);
                (ends, ways) = ((at, at), None);
                false
            }
            Step::Line(from, to) => {
                let (from, to) = (back.apply(from.0, from.1), back.apply(to.0, to.1));
                let Some(way) = unit(from, to) else {
                    return false;
                };
                ends.1 = to;
                let before = ways.replace((ways.map_or(way, |ways| ways.0), way));
                held.body(from, to, way)
                    || before.is_some_and(|(_, before)| held.joins(before, way, from))
            }
            Step::Ends(is_closed) => match (ways, is_closed) {
                (Some((first, last)), true) => held.joins(last, first, ends.0),
                (Some(((x, y), last)), false) => {
                    held.ends(ends.0, (-x, -y)) || held.ends(ends.1, last)
                }
                // One point, which only a cap paints.
                (None, _) => held.dot(ends.0),
            },
        })
    }
}

/// A pen beside the area that is asked about, both in the space the pen is held in, where
/// it is round.
struct Held<'a> {
    nib: &'a Nib,
    half: f64,
    /// The corners of the area, in turn.
    target: [Point; 4],
    /// Where a point of a line may stand for the pen to reach the area.
    near: Bounds,
}

impl Held<'_> {
    fn is_near(&self, (x, y): Point) -> bool {
        meet(self.near, [x, y, x, y]).is_some()
    }

    /// Whether the line from `from` to `to`, which goes `way`, is in the area.
    fn body(&self, from: Point, to: Point, way: Point) -> bool {
        let is_near = bounds_of([from, to]).is_some_and(|line| meet(self.near, line).is_some());
        let beside = |(x, y): Point, by: f64| (x - way.1 * by, y + way.0 * by);
        let half = self.half;
        let line = [
            beside(from, half),
            beside(to, half),
            beside(to, -half),
            beside(from, -half),
        ];
        is_near && over(&line, &self.target)
    }

    /// Whether the corner at `at` is, where a line that goes `way` follows one that went
    /// `before` (8.4.3.4).
    fn joins(&self, before: Point, way: Point, at: Point) -> bool {
        if !self.is_near(at) || before == way {
            return false;
        }
        if self.nib.join == LineJoin::Round {
            return self.disc(at);
        }
        // On the outer side of the turn: to the right of one to the left.
        let turn = before.0 * way.1 - before.1 * way.0;
        let by = if turn > 0.0 { -self.half } else { self.half };
        let beside = |way: Point| (-way.1 * by, way.0 * by);
        let ((ax, ay), (bx, by)) = (beside(before), beside(way));
        let stand = |x: f64, y: f64| (at.0 + x, at.1 + y);
        // How much of the way before is in the way after: the miter is as long as the pen
        // is wide over the root of half of one and that (8.4.3.5).
        let on = 1.0 + before.0 * way.0 + before.1 * way.1;
        let limit = self.nib.miter_limit;
        if self.nib.join == LineJoin::Miter && limit * limit * on >= 2.0 {
            let tip = stand((ax + bx) / on, (ay + by) / on);
            return over(&[at, stand(ax, ay), tip, stand(bx, by)], &self.target);
        }
        over(&[at, stand(ax, ay), stand(bx, by)], &self.target)
    }

    /// Whether the end at `at` of a line that goes `way` there is, past the line (8.4.3.3).
    fn ends(&self, at: Point, way: Point) -> bool {
        self.is_near(at)
            && match self.nib.cap {
                LineCap::Butt => false,
                LineCap::Round => self.disc(at),
                LineCap::Square => {
                    let past = (at.0 + way.0 * self.half, at.1 + way.1 * self.half);
                    self.body(at, past, way)
                }
            }
    }

    /// Whether a line of no length at `at` is.
    fn dot(&self, at: Point) -> bool {
        let (left, right) = ((at.0 - self.half, at.1), (at.0 + self.half, at.1));
        self.is_near(at)
            && match self.nib.cap {
                LineCap::Butt => false,
                LineCap::Round => self.disc(at),
                LineCap::Square => self.body(left, right, (1.0, 0.0)),
            }
    }

    /// Whether the pen is in the area, held at `at`.
    fn disc(&self, at: Point) -> bool {
        let sides = self.target.iter().zip(self.target.iter().cycle().skip(1));
        let mut turns = (false, false);
        let mut is_met = false;
        for (from, to) in sides {
            let (side, out) = (
                (to.0 - from.0, to.1 - from.1),
                (at.0 - from.0, at.1 - from.1),
            );
            let turn = side.0 * out.1 - side.1 * out.0;
            turns = (turns.0 || turn < 0.0, turns.1 || turn > 0.0);
            let long = side.0 * side.0 + side.1 * side.1;
            let along = (side.0 * out.0 + side.1 * out.1) / long;
            let along = if along.is_finite() {
                along.clamp(0.0, 1.0)
            } else {
                0.0
            };
            let off = (out.0 - along * side.0, out.1 - along * side.1);
            is_met |= off.0 * off.0 + off.1 * off.1 < self.half * self.half;
        }
        is_met || turns != (true, true)
    }
}

/// What is asked for of a rectangle: all of it but a sliver on each side, or half of one
/// that is hardly wider than two.
fn inset([x0, y0, x1, y1]: Bounds) -> Bounds {
    let by = |low: f64, high: f64| SLIVER.min((high - low) / 4.0);
    let (x, y) = (by(x0, x1), by(y0, y1));
    [x0 + x, y0 + y, x1 - x, y1 - y]
}

/// Whether a place there is told from another.
fn is_near((x, y): &Point) -> bool {
    x.abs() < FARTHEST && y.abs() < FARTHEST
}

/// Whether every place that `path` goes by is.
fn is_told(path: &[PathSegment]) -> bool {
    path.iter().all(|segment| match *segment {
        PathSegment::MoveTo { x, y } | PathSegment::LineTo { x, y } => is_near(&(x, y)),
        PathSegment::CurveTo {
            x1,
            y1,
            x2,
            y2,
            x3,
            y3,
        } => [(x1, y1), (x2, y2), (x3, y3)].iter().all(is_near),
        PathSegment::Close => true,
    })
}

/// The most that `space` makes of a length, or a little more.
fn stretch(space: &Matrix) -> f64 {
    let Matrix { a, b, c, d, .. } = *space;
    (a * a + b * b + c * c + d * d).sqrt()
}

/// The way from `from` to `to`, one long; none where that is no way.
fn unit(from: Point, to: Point) -> Option<Point> {
    let (x, y) = (to.0 - from.0, to.1 - from.1);
    let long = (x * x + y * y).sqrt();
    (long.is_finite() && long > 0.0).then(|| (x / long, y / long))
}

/// Whether two shapes that bulge everywhere are over one another: the corners of each in
/// turn, or the two ends of a line. They are not where they only touch.
fn over(one: &[Point], other: &[Point]) -> bool {
    let across = |shape: &[Point], (x, y): Point| {
        let far = shape.iter().map(|point| point.0 * x + point.1 * y);
        far.fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), at| {
            (low.min(at), high.max(at))
        })
    };
    // Some side of a shape has the one on this side of it and the other on that, if a line
    // has.
    let parts = |shape: &[Point]| {
        let next = shape.iter().cycle().skip(1);
        shape.iter().zip(next).any(|(from, to)| {
            let way = (from.1 - to.1, to.0 - from.0);
            let ((low, high), (from, to)) = (across(one, way), across(other, way));
            way != (0.0, 0.0) && (high <= from || to <= low)
        })
    };
    !parts(one) && !parts(other)
}

/// What a path is, as [`walk`] says it.
enum Step {
    /// A subpath begins.
    Begins(Point),
    Line(Point, Point),
    /// The subpath is over: closed, or where its last line ended.
    Ends(bool),
}

/// Goes along the lines of `path`, one subpath after another, until `look` has seen
/// enough, and says whether it has. A curve is chords, and one alone where it does not
/// come near `area`: on the same side of that then.
fn walk(path: &[PathSegment], area: Bounds, mut look: impl FnMut(Step) -> bool) -> bool {
    let mut begins = (0.0, 0.0);
    let mut at = begins;
    let mut is_open = false;
    for segment in path {
        let (to, curve) = match *segment {
            PathSegment::MoveTo { x, y } => {
                if is_open && look(Step::Ends(false)) {
                    return true;
                }
                (begins, at, is_open) = ((x, y), (x, y), true);
                if look(Step::Begins(at)) {
                    return true;
                }
                continue;
            }
            PathSegment::Close => {
                let closes = is_open && at != begins && look(Step::Line(at, begins));
                if closes || (is_open && look(Step::Ends(true))) {
                    return true;
                }
                (at, is_open) = (begins, false);
                continue;
            }
            PathSegment::LineTo { x, y } => ((x, y), None),
            PathSegment::CurveTo {
                x1,
                y1,
                x2,
                y2,
                x3,
                y3,
            } => ((x3, y3), Some(((x1, y1), (x2, y2)))),
        };
        if !is_open {
            is_open = true;
            if look(Step::Begins(at)) {
                return true;
            }
        }
        let from = at;
        let chords = curve.map_or(1, |(one, two)| chords(from, one, two, to, area));
        for chord in 1..=chords {
            let next = match curve {
                Some((one, two)) if chord < chords => {
                    let t = f64::from(chord) / f64::from(chords);
                    cubic([from, one, two, to], t)
                }
                _ => to,
            };
            if look(Step::Line(at, next)) {
                return true;
            }
            at = next;
        }
    }
    is_open && look(Step::Ends(false))
}

/// The point at `t` of the curve that four points make (8.5.2.2).
fn cubic(points: [Point; 4], t: f64) -> Point {
    let u = 1.0 - t;
    let parts = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
    let parts = parts.iter().zip(points);
    parts.fold((0.0, 0.0), |(x, y), (part, at)| {
        (x + part * at.0, y + part * at.1)
    })
}

/// How many chords the curve from `from` to `to` is looked at as, beside `area`.
fn chords(from: Point, one: Point, two: Point, to: Point, area: Bounds) -> u32 {
    let is_near = bounds_of([from, one, two, to]).is_some_and(|own| meet(own, area).is_some());
    if !is_near {
        return 1;
    }
    let bend = |a: Point, b: Point, c: Point| {
        let (x, y) = (a.0 - 2.0 * b.0 + c.0, a.1 - 2.0 * b.1 + c.1);
        (x * x + y * y).sqrt()
    };
    // A chord over the part t of a curve is no further from it than an eighth of t squared
    // times six times the most that it bends.
    let most = bend(from, one, two).max(bend(one, two, to));
    let count = (0.75 * most / FLATNESS).sqrt().ceil();
    // Held to the bound, and one where it is no number.
    count.clamp(1.0, f64::from(MOST_CHORDS)) as u32
}

#[cfg(test)]
mod tests {
    use tinker_pdf_raster::fill::fill;
    use tinker_pdf_raster::geom::FillRule;
    use tinker_pdf_raster::stroke::stroke_mapped;

    use super::*;
    use crate::analysis::{raster_path, stroke_style};

    /// The path that `text` writes, as a stream does.
    fn path(text: &str) -> Vec<PathSegment> {
        let mut numbers: Vec<f64> = Vec::new();
        let mut path = Vec::new();
        for word in text.split_whitespace() {
            if let Ok(number) = word.parse() {
                numbers.push(number);
                continue;
            }
            path.push(match (word, numbers.as_slice()) {
                ("m", &[x, y]) => PathSegment::MoveTo { x, y },
                ("l", &[x, y]) => PathSegment::LineTo { x, y },
                ("c", &[x1, y1, x2, y2, x3, y3]) => PathSegment::CurveTo {
                    x1,
                    y1,
                    x2,
                    y2,
                    x3,
                    y3,
                },
                ("h", []) => PathSegment::Close,
                _ => panic!("{word} is none of it"),
            });
            numbers.clear();
        }
        path
    }

    const SQUARE: &str = "10 10 m 30 10 l 30 30 l 10 30 l h";
    const CIRCLE: &str = "20 0 m 31 0 40 9 40 20 c 40 31 31 40 20 40 c 9 40 0 31 0 20 c \
         0 9 9 0 20 0 c h";
    /// A square in a square, both drawn the same way round.
    const FRAME: &str = "0 0 m 100 0 l 100 100 l 0 100 l h 10 10 m 90 10 l 90 90 l 10 90 l h";

    fn nib(width: f64, cap: LineCap, join: LineJoin) -> Nib {
        let miter_limit = 10.0;
        Nib {
            width,
            cap,
            join,
            miter_limit,
        }
    }

    /// What is filled stands where its rule has it: its edges say it, and where none is near
    /// what it goes round.
    #[test]
    fn a_fill_stands_where_its_rule_has_it() {
        use Stands::{Apart, Covered, Partly, Unmeasured};
        let all = [f64::MIN, f64::MIN, f64::MAX, f64::MAX];
        for (shape, evenly, area, stands) in [
            (SQUARE, false, [0.0, 0.0, 40.0, 40.0], Covered),
            (SQUARE, false, [10.0, 10.0, 30.0, 30.0], Covered),
            (SQUARE, false, [10.0, 10.0, 30.0, 29.9], Partly),
            (SQUARE, false, [20.0, 20.0, 60.0, 60.0], Partly),
            (SQUARE, false, [15.0, 15.0, 16.0, 16.0], Partly),
            (SQUARE, false, [30.0, 10.0, 60.0, 30.0], Apart),
            (SQUARE, false, [31.0, 10.0, 60.0, 30.0], Apart),
            (SQUARE, false, all, Covered),
            // Its box is met, and it is not.
            (CIRCLE, false, [0.0, 0.0, 5.0, 5.0], Apart),
            (CIRCLE, false, [0.0, 0.0, 6.5, 6.5], Partly),
            (CIRCLE, false, [0.0, 0.0, 40.0, 40.0], Covered),
            (FRAME, true, [20.0, 20.0, 80.0, 80.0], Apart),
            (FRAME, false, [20.0, 20.0, 80.0, 80.0], Partly),
            // One that is not closed is closed to be filled.
            (
                "0 0 m 40 0 l 0 40 l",
                false,
                [15.0, 15.0, 60.0, 60.0],
                Partly,
            ),
            // One that encloses nothing is a line.
            ("0 10 m 40 10 l h", false, [10.0, 0.0, 20.0, 20.0], Partly),
            ("0 10 m 40 10 l h", false, [-1.0, 0.0, 41.0, 20.0], Covered),
            ("0 10 m 40 10 l h", false, [10.0, 10.0, 20.0, 20.0], Apart),
            // One that is no line.
            ("20 20 m h", false, [0.0, 0.0, 40.0, 40.0], Apart),
            (
                "20 20 l 30 30 l",
                false,
                [100.0, 0.0, 140.0, 40.0],
                Unmeasured,
            ),
            (
                "0 0 m 1e80 5 l h",
                false,
                [100.0, 0.0, 140.0, 40.0],
                Unmeasured,
            ),
        ] {
            let path = path(shape);
            let painted = Painted {
                path: &path,
                fill: Some(evenly),
                stroke: None,
            };
            assert_eq!(painted.stands(&[area], || None), stands, "{shape} {area:?}");
        }
    }

    /// Rectangles beside one another cover together what none of them does alone, and a clip
    /// lets a path be covered by less.
    #[test]
    fn a_path_is_covered_by_all_the_rectangles_as_far_as_it_is_seen() {
        use Stands::{Apart, Covered, Partly};
        let left = [0.0, 0.0, 20.0, 40.0];
        let right = [20.0, 0.0, 40.0, 40.0];
        let low = [-5.0, -5.0, 45.0, 25.0];
        for (areas, clip, stands) in [
            (vec![left, right], None, Covered),
            (vec![left, [20.01, 0.0, 40.0, 40.0]], None, Partly),
            (vec![left, right, low], None, Covered),
            (vec![low, [0.0, 24.0, 40.0, 40.0]], None, Covered),
            (vec![low, [0.0, 26.0, 40.0, 40.0]], None, Partly),
            // The clip shows the part that is covered, more, none of it, and none at all.
            (vec![left], Some([5.0, 5.0, 20.0, 60.0]), Covered),
            (vec![left], Some([5.0, 5.0, 21.0, 60.0]), Partly),
            (vec![left], Some([25.0, 5.0, 60.0, 60.0]), Partly),
            (vec![left], Some([50.0, 50.0, 60.0, 60.0]), Partly),
            (vec![left, right], Some([50.0, 50.0, 60.0, 60.0]), Covered),
            (
                vec![[50.0, 0.0, 60.0, 9.0]],
                Some([50.0, 0.0, 60.0, 9.0]),
                Apart,
            ),
        ] {
            let path = path(SQUARE);
            let painted = Painted {
                path: &path,
                fill: Some(false),
                stroke: None,
            };
            assert_eq!(
                painted.stands(&areas, || clip),
                stands,
                "{areas:?} {clip:?}"
            );
        }
    }

    /// A stroke is as wide as its pen, and has the caps and the joins that it is drawn with.
    #[test]
    fn a_stroke_stands_where_its_pen_goes() {
        use LineCap::{Butt, Round, Square};
        use LineJoin::Miter;
        use Stands::{Apart, Covered, Partly};
        let line = "0 50 m 100 50 l";
        let corner = "0 0 m 40 0 l 40 40 l";
        let plain = Matrix::IDENTITY;
        let tall = Matrix {
            d: 3.0,
            ..Matrix::IDENTITY
        };
        let none = Matrix {
            a: 0.0,
            ..Matrix::IDENTITY
        };
        for (shape, nib, space, area, stands) in [
            (
                line,
                nib(10.0, Butt, Miter),
                plain,
                [20.0, 54.0, 30.0, 60.0],
                Partly,
            ),
            (
                line,
                nib(10.0, Butt, Miter),
                plain,
                [20.0, 55.0, 30.0, 60.0],
                Apart,
            ),
            (
                line,
                nib(10.0, Butt, Miter),
                plain,
                [0.0, 45.0, 100.0, 55.0],
                Covered,
            ),
            (
                line,
                nib(10.0, Butt, Miter),
                tall,
                [20.0, 64.0, 30.0, 70.0],
                Partly,
            ),
            (
                line,
                nib(10.0, Butt, Miter),
                tall,
                [20.0, 65.0, 30.0, 70.0],
                Apart,
            ),
            (
                line,
                nib(0.0, Butt, Miter),
                plain,
                [20.0, 40.0, 30.0, 60.0],
                Partly,
            ),
            (
                line,
                nib(0.0, Butt, Miter),
                plain,
                [20.0, 50.1, 30.0, 60.0],
                Apart,
            ),
            (
                line,
                nib(9.0, Butt, Miter),
                none,
                [20.0, 50.1, 30.0, 60.0],
                Apart,
            ),
            // Past its end, and in the corner of the square there.
            (
                line,
                nib(10.0, Butt, Miter),
                plain,
                [100.0, 40.0, 110.0, 60.0],
                Apart,
            ),
            (
                line,
                nib(10.0, Round, Miter),
                plain,
                [104.0, 40.0, 110.0, 60.0],
                Partly,
            ),
            (
                line,
                nib(10.0, Round, Miter),
                plain,
                [104.0, 54.0, 110.0, 60.0],
                Apart,
            ),
            (
                line,
                nib(10.0, Square, Miter),
                plain,
                [104.0, 54.0, 110.0, 60.0],
                Partly,
            ),
            (
                line,
                nib(10.0, Square, Miter),
                plain,
                [105.0, 40.0, 110.0, 60.0],
                Apart,
            ),
            (
                line,
                nib(10.0, Square, Miter),
                plain,
                [-10.0, 40.0, -4.0, 60.0],
                Partly,
            ),
            (
                line,
                nib(10.0, Square, Miter),
                plain,
                [-5.0, 45.0, 105.0, 55.0],
                Covered,
            ),
            // The outer side of a corner, by each join.
            (
                corner,
                nib(10.0, Butt, Miter),
                plain,
                [44.0, -5.0, 50.0, -4.0],
                Partly,
            ),
            (
                corner,
                nib(10.0, Butt, LineJoin::Round),
                plain,
                [44.0, -5.0, 50.0, -4.0],
                Apart,
            ),
            (
                corner,
                nib(10.0, Butt, LineJoin::Round),
                plain,
                [43.0, -5.0, 50.0, -3.0],
                Partly,
            ),
            (
                corner,
                nib(10.0, Butt, LineJoin::Bevel),
                plain,
                [43.0, -5.0, 50.0, -3.0],
                Apart,
            ),
            (
                corner,
                nib(10.0, Butt, LineJoin::Bevel),
                plain,
                [42.0, -5.0, 50.0, -2.0],
                Partly,
            ),
            // One that is closed is joined where it begins.
            (
                "0 0 m 40 0 l 40 40 l h",
                nib(10.0, Butt, Miter),
                plain,
                [-9.0, -5.0, -8.0, -4.0],
                Partly,
            ),
            (
                "0 0 m 40 0 l 40 40 l 0 0 l",
                nib(10.0, Butt, Miter),
                plain,
                [-9.0, -5.0, -8.0, -4.0],
                Apart,
            ),
            // A point is what the cap makes of it.
            (
                "50 50 m 50 50 l",
                nib(10.0, Butt, Miter),
                plain,
                [40.0, 40.0, 60.0, 60.0],
                Apart,
            ),
            (
                "50 50 m 50 50 l",
                nib(10.0, Round, Miter),
                plain,
                [40.0, 40.0, 60.0, 60.0],
                Covered,
            ),
            (
                "50 50 m h",
                nib(10.0, Round, Miter),
                plain,
                [54.0, 40.0, 60.0, 60.0],
                Partly,
            ),
            // The renderer has one that nothing follows as well.
            (
                "50 50 m",
                nib(10.0, Round, Miter),
                plain,
                [54.0, 40.0, 60.0, 60.0],
                Partly,
            ),
            // A frame about a rectangle does not reach it, and a pen as wide does.
            (
                FRAME,
                nib(1.0, Butt, Miter),
                plain,
                [20.0, 20.0, 80.0, 80.0],
                Apart,
            ),
            (
                FRAME,
                nib(200.0, Butt, Miter),
                plain,
                [20.0, 20.0, 80.0, 80.0],
                Partly,
            ),
        ] {
            let path = path(shape);
            let painted = Painted {
                path: &path,
                fill: None,
                stroke: Some((nib, space)),
            };
            let said = format!("{shape} {nib:?} {area:?}");
            assert_eq!(painted.stands(&[area], || None), stands, "{said}");
        }
        // The miter past its limit is none.
        let sharp = path("0 0 m 40 2 l 0 4 l");
        for (miter_limit, stands) in [(30.0, Partly), (10.0, Apart)] {
            let mut pen = nib(2.0, Butt, Miter);
            pen.miter_limit = miter_limit;
            let painted = Painted {
                path: &sharp,
                fill: None,
                stroke: Some((pen, plain)),
            };
            assert_eq!(painted.stands(&[[45.0, 0.0, 60.0, 4.0]], || None), stands);
        }
    }

    /// What is said of a path is what the renderer paints of it: of many paths, pens and
    /// spaces, one that is said to be nowhere in a rectangle leaves every pixel of that as
    /// it was, and one that is well inside leaves a mark there.
    #[test]
    fn a_path_stands_where_the_renderer_paints_it() {
        // A generator of the test's own (SplitMix64), for the same shapes everywhere.
        let mut state = 11u64;
        let mut next = |most: u64| {
            state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = state;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            (z ^ (z >> 31)) % most
        };
        let (mut met, mut apart) = (0, 0);
        for round in 0..600 {
            let mut point = || (next(100) as f64 - 34.0, next(100) as f64 - 34.0);
            let ((x, y), (x1, y1), (x2, y2), (x3, y3)) = (point(), point(), point(), point());
            let mut shape = vec![
                PathSegment::MoveTo { x, y },
                PathSegment::LineTo { x: x1, y: y1 },
            ];
            shape.push(match next(2) {
                0 => PathSegment::LineTo { x: x2, y: y2 },
                _ => PathSegment::CurveTo {
                    x1,
                    y1: y2,
                    x2,
                    y2: y3,
                    x3,
                    y3,
                },
            });
            if next(2) == 0 {
                shape.push(PathSegment::Close);
            }
            let caps = [LineCap::Butt, LineCap::Round, LineCap::Square];
            let joins = [LineJoin::Miter, LineJoin::Round, LineJoin::Bevel];
            let mut pen = nib(
                1.0 + next(12) as f64,
                caps[next(3) as usize],
                joins[next(3) as usize],
            );
            pen.miter_limit = 1.0 + next(9) as f64;
            let space = Matrix {
                a: 1.0 + next(3) as f64 / 2.0,
                b: next(3) as f64 / 2.0,
                c: -(next(3) as f64) / 4.0,
                d: 0.5 + next(3) as f64 / 2.0,
                ..Matrix::IDENTITY
            };
            let is_filled = next(2) == 0;
            let painted = Painted {
                path: &shape,
                fill: is_filled.then_some(false),
                stroke: (!is_filled).then_some((pen, space)),
            };
            let outline = if is_filled {
                raster_path(&shape)
            } else {
                let state = tinker_pdf_content::GraphicsState {
                    line_width: pen.width,
                    line_cap: pen.cap,
                    line_join: pen.join,
                    miter_limit: pen.miter_limit,
                    ..tinker_pdf_content::GraphicsState::default()
                };
                let back = inverse(&space).expect("it has one");
                let held = |m: &Matrix| tinker_pdf_raster::image::Transform {
                    a: m.a,
                    b: m.b,
                    c: m.c,
                    d: m.d,
                    e: m.e,
                    f: m.f,
                };
                let user = raster_path(&shape).mapped(&held(&back));
                stroke_mapped(&user, &stroke_style(&state), &held(&space), 0.0, 0.01, None)
            };
            // A square of 32 pixels, each of which is one of the units here.
            let mask = fill(&outline, FillRule::NonZero, 0, 0, 32, 32, 0.01, None);
            let is_marked = mask.data.iter().any(|coverage| *coverage > 0);
            let said = format!("{round}: {shape:?} {pen:?} {space:?} filled {is_filled}");
            let stands = |area: Bounds| painted.stands(&[area], || None);
            if stands([-0.1, -0.1, 32.1, 32.1]) == Stands::Apart {
                assert!(!is_marked, "{said}");
                apart += 1;
            }
            if stands([1.0, 1.0, 31.0, 31.0]) != Stands::Apart {
                assert!(is_marked, "{said}");
                met += 1;
            }
        }
        assert!(met > 100 && apart > 100, "both are met: {met} {apart}");
    }
}
