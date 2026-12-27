//! What a page paints, sorted for a reader of forms: lines, grounds and marks, in the
//! frame the page is read in (`docs/design/form-detection.md`, "Lines, grounds and
//! marks").

use std::collections::BTreeMap;

use tinker_pdf_content::PathSegment;

use super::frame::{ordered, Frame};
use super::sweep::{last_holding, Rect};
use crate::reading_order::ordered as key;
use crate::vector::{ItemKind, Paint, PathItem, VectorPage, VectorScope};
use crate::BlendMode;

/// How thick a line may be, in points. The cell of a comb and a square to tick are
/// wider than that, and a bar is no rule.
pub(super) const LINE_WIDTH: f64 = 4.0;

/// How far a straight piece may lean over its length and still be a line along an
/// axis, and how near two lines along one axis may stand and be one, in points.
const SLACK: f64 = 0.5;

/// The widest gap in points between two pieces that follow each other and are one: two
/// boxes drawn apart are further off, and rounding leaves less.
const GAP: f64 = 0.75;

/// The widest gap between two dots of a row, in lengths of a dot.
const DOT_GAP: f64 = 2.5;

/// How many times as long as it is thick ink no longer than a line is thick is to be a
/// short line rather than a dot of either axis, as the tick of a comb is.
const DASH: f64 = 1.5;

/// The shortest line kept, in points: a comb's ticks are longer.
const SHORTEST: f64 = 2.0;

/// How far apart, in every channel, two colours of 0 to 1 may be and still look the
/// same.
pub(super) const SEEN: f64 = 0.02;

/// A colour, its red, green and blue of 0 to 1.
pub(super) type Colour = [f64; 3];

/// The paper.
pub(super) const WHITE: Colour = [1.0; 3];

/// Straight ink along one axis: where it begins and ends along it, and its edges
/// across it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Line {
    pub from: f64,
    pub to: f64,
    pub lo: f64,
    pub hi: f64,
}

impl Line {
    /// Its middle across its length.
    pub fn at(&self) -> f64 {
        (self.lo + self.hi) / 2.0
    }

    pub fn length(&self) -> f64 {
        self.to - self.from
    }
}

/// A filled rectangle that is no line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Ground {
    pub rect: Rect,
    /// The colour it shows, over what it lies on.
    pub colour: Colour,
    /// Whether nothing under it shows through.
    opaque: bool,
}

#[cfg(test)]
impl Ground {
    /// An opaque ground.
    pub fn new(rect: Rect, colour: Colour) -> Ground {
        Ground {
            rect,
            colour,
            opaque: true,
        }
    }
}

/// What a page paints, in the frame, mirrored where the page is read from the right.
#[derive(Clone, Debug, Default)]
pub(super) struct Ink {
    /// The lines along the text, their places along `x` and their edges along `y`.
    pub flat: Vec<Line>,
    /// The lines across it, their places along `y` and their edges along `x`.
    pub upright: Vec<Line>,
    /// The grounds, in the order painted.
    pub grounds: Vec<Ground>,
    /// The boxes of what is neither.
    pub marks: Vec<Rect>,
}

/// More shapes of one sort on a page than are read
/// ([`crate::ReadingLimits::max_table_rules`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct TooMany;

/// A paint's colour, and how much of what is under it shows.
#[derive(Clone, Copy, Debug)]
struct Shade {
    light: Colour,
    alpha: f64,
    /// Whether it multiplies what is under it rather than covering it (11.3.5.2).
    multiplies: bool,
    /// Whether the colour is known: a pattern has none of its own.
    known: bool,
}

impl Shade {
    /// The shade `paint` puts down in `item`, or `None` for one that cannot be seen at
    /// all.
    fn of(paint: &Paint, item: &PathItem, page: &VectorPage) -> Option<Shade> {
        let mut alpha = paint.alpha;
        let mut multiplies = item.blend == BlendMode::Multiply;
        for scope in item.scopes.iter().filter_map(|at| page.scopes.get(*at)) {
            if let VectorScope::Group {
                fill_alpha, blend, ..
            } = scope
            {
                alpha *= fill_alpha;
                multiplies |= *blend == BlendMode::Multiply;
            }
        }
        (alpha > SEEN).then(|| Shade {
            light: paint.light.map(|v| f64::from(v) / 255.0),
            alpha: alpha.min(1.0),
            multiplies,
            known: paint.pattern.is_none(),
        })
    }

    /// The colour that shows where it lies on `under`.
    fn over(self, under: Colour) -> Colour {
        let mut out = under;
        for (channel, light) in out.iter_mut().zip(self.light) {
            let top = if self.multiplies {
                light * *channel
            } else {
                light
            };
            *channel = top * self.alpha + *channel * (1.0 - self.alpha);
        }
        out
    }

    fn opaque(self) -> bool {
        self.alpha > 1.0 - SEEN && !self.multiplies
    }
}

/// Whether two colours can be told apart.
pub(super) fn differ(a: Colour, b: Colour) -> bool {
    a.iter().zip(b).any(|(a, b)| (a - b).abs() >= SEEN)
}

/// How light a colour is, of 0 to 1.
pub(super) fn luminance(colour: Colour) -> f64 {
    let [r, g, b] = colour;
    0.299 * r + 0.587 * g + 0.114 * b
}

/// What a piece of a path is.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Shape {
    /// Straight ink, along the text or across it.
    Line { flat: bool },
    /// Ink as small as a line is thick both ways, which may be a dot of one.
    Dot,
    /// Ink of any other shape.
    Mark,
}

/// A line, a dot or a mark as painted, before anything is known of what is over it.
#[derive(Clone, Copy, Debug)]
struct Piece {
    shape: Shape,
    rect: Rect,
    shade: Shade,
    /// How many grounds were painted before it.
    after: usize,
}

/// A ground as painted: in a shade, or, for the hole of a ring, showing what the
/// ground of that place is painted on.
#[derive(Clone, Copy, Debug)]
struct Painted {
    rect: Rect,
    shade: Option<Shade>,
    /// For a hole, the ground it is a hole in.
    hole_in: Option<usize>,
}

/// The pieces and grounds of a page as they are painted.
#[derive(Default)]
struct Paints {
    /// How many of each sort are read.
    most: usize,
    lines: usize,
    pieces: Vec<Piece>,
    grounds: Vec<Painted>,
    marks: usize,
}

impl Paints {
    fn piece(&mut self, shape: Shape, rect: Rect, shade: Shade) -> Result<(), TooMany> {
        let count = match shape {
            Shape::Line { .. } | Shape::Dot => &mut self.lines,
            Shape::Mark => &mut self.marks,
        };
        *count += 1;
        if *count > self.most {
            return Err(TooMany);
        }
        self.pieces.push(Piece {
            shape,
            rect,
            shade,
            after: self.grounds.len(),
        });
        Ok(())
    }

    fn ground(&mut self, painted: Painted) -> Result<(), TooMany> {
        if self.grounds.len() >= self.most {
            return Err(TooMany);
        }
        self.grounds.push(painted);
        Ok(())
    }
}

/// The part of `rect` in `within`, or `None` where there is none.
fn cut(rect: Rect, within: Rect) -> Option<Rect> {
    let out = (
        rect.0.max(within.0),
        rect.1.max(within.1),
        rect.2.min(within.2),
        rect.3.min(within.3),
    );
    (out.0 <= out.2 && out.1 <= out.3).then_some(out)
}

/// Whether `outer` reaches as far as `inner` on every side.
pub(super) fn covers(outer: Rect, inner: Rect, slack: f64) -> bool {
    outer.0 <= inner.0 + slack
        && outer.1 <= inner.1 + slack
        && outer.2 >= inner.2 - slack
        && outer.3 >= inner.3 - slack
}

/// One side of a subpath, straight or a curve.
#[derive(Clone, Copy, Debug)]
struct Side {
    from: (f64, f64),
    to: (f64, f64),
    curve: bool,
}

/// The subpaths of `segments` in `frame`, each closed where `closed` says that a fill
/// closes them (8.5.3.3).
fn subpaths(segments: &[PathSegment], frame: Frame, closed: bool) -> Vec<Vec<Side>> {
    let mut out: Vec<Vec<Side>> = Vec::new();
    let mut sides: Vec<Side> = Vec::new();
    let mut start: Option<(f64, f64)> = None;
    let mut at: Option<(f64, f64)> = None;
    let finite = |p: (f64, f64)| p.0.is_finite() && p.1.is_finite();
    let mut close =
        |sides: &mut Vec<Side>, start: Option<(f64, f64)>, at: Option<(f64, f64)>, shut: bool| {
            if let (Some(from), Some(to), true) = (at, start, shut) {
                if from != to {
                    sides.push(Side {
                        from,
                        to,
                        curve: false,
                    });
                }
            }
            if !sides.is_empty() {
                out.push(std::mem::take(sides));
            }
        };
    for segment in segments {
        let (to, curve) = match *segment {
            PathSegment::MoveTo { x, y } => {
                close(&mut sides, start, at, closed);
                let to = frame.point((x, y));
                start = finite(to).then_some(to);
                at = start;
                continue;
            }
            PathSegment::Close => {
                close(&mut sides, start, at, true);
                at = start;
                continue;
            }
            PathSegment::LineTo { x, y } => ((x, y), false),
            PathSegment::CurveTo { x3, y3, .. } => ((x3, y3), true),
        };
        let to = frame.point(to);
        if !finite(to) {
            continue;
        }
        if let Some(from) = at {
            sides.push(Side { from, to, curve });
        }
        start = start.or(Some(to));
        at = Some(to);
    }
    close(&mut sides, start, at, closed);
    out
}

/// The box of the points of `sides`.
fn bounds(sides: &[Side]) -> Option<Rect> {
    let mut out: Option<Rect> = None;
    for (x, y) in sides.iter().flat_map(|side| [side.from, side.to]) {
        out = Some(out.map_or((x, y, x, y), |b| {
            (b.0.min(x), b.1.min(y), b.2.max(x), b.3.max(y))
        }));
    }
    out
}

/// Twice the area the points of `sides` go round, by the sign of the way they do.
fn turned_area(sides: &[Side]) -> f64 {
    sides
        .iter()
        .map(|side| side.from.0 * side.to.1 - side.to.0 * side.from.1)
        .sum()
}

/// The rectangle `sides` go round, its corners rounded or not: every straight piece on
/// one of its sides, every curve from one side to the next, and enough of them
/// straight that it is no circle.
fn rectangle(sides: &[Side], slack: f64) -> Option<Rect> {
    let rect = bounds(sides)?;
    let (x0, y0, x1, y1) = rect;
    let (width, height) = (x1 - x0, y1 - y0);
    let near = |a: f64, b: f64| (a - b).abs() <= slack;
    let mut straight = [0.0f64; 4];
    let mut curves = false;
    for side in sides {
        let ((ax, ay), (bx, by)) = (side.from, side.to);
        if side.curve {
            curves = true;
            let upright = |x: f64| near(x, x0) || near(x, x1);
            let flat = |y: f64| near(y, y0) || near(y, y1);
            if !((upright(ax) && flat(by)) || (flat(ay) && upright(bx))) {
                return None;
            }
            continue;
        }
        let along = [
            (near(ay, y0) && near(by, y0), (bx - ax).abs()),
            (near(ay, y1) && near(by, y1), (bx - ax).abs()),
            (near(ax, x0) && near(bx, x0), (by - ay).abs()),
            (near(ax, x1) && near(bx, x1), (by - ay).abs()),
        ];
        let on = (0..4).find(|at| along.get(*at).is_some_and(|(on, _)| *on))?;
        if let (Some(sum), Some((_, length))) = (straight.get_mut(on), along.get(on)) {
            *sum += length;
        }
    }
    let [low, high, left, right] = straight;
    let whole = if curves {
        low + high + left + right >= 0.3 * 2.0 * (width + height)
    } else {
        low.min(high) >= 0.9 * width && left.min(right) >= 0.9 * height
    };
    whole.then_some(rect)
}

/// What ink is that is no thicker than a line is, `widest`, one way or the other, where
/// it is `filled`, or as good as.
fn thin(width: f64, height: f64, filled: bool, widest: f64) -> Shape {
    let (long, thick) = (width.max(height), width.min(height));
    if long <= widest && long < DASH * thick {
        Shape::Dot
    } else if filled {
        Shape::Line {
            flat: width >= height,
        }
    } else {
        Shape::Mark
    }
}

/// How a page's paths are taken apart.
struct Reader<'a> {
    page: &'a VectorPage,
    frame: Frame,
    /// The crop box, in the frame.
    crop: Rect,
    /// A point, in units of the page.
    pt: f64,
    out: Paints,
}

impl Reader<'_> {
    /// Takes `item` apart, where it is ink of the page.
    fn item(&mut self, item: &PathItem) -> Result<(), TooMany> {
        if item.kind == ItemKind::Clip || item.glyph {
            return Ok(());
        }
        let mut scopes = item
            .scopes
            .iter()
            .filter_map(|at| self.page.scopes.get(*at));
        if scopes.any(|scope| {
            matches!(
                scope,
                VectorScope::Marked { visible: false, .. }
                    | VectorScope::SoftMask { .. }
                    | VectorScope::Annotation { .. }
            )
        }) {
            return Ok(());
        }
        let Some(shown) = item
            .visible
            .and_then(|visible| cut(self.frame.rect(visible), self.crop))
        else {
            return Ok(());
        };
        if let Some(shade) = item
            .fill
            .as_ref()
            .and_then(|paint| Shade::of(paint, item, self.page))
        {
            self.fill(item, shade, shown)?;
        }
        if let Some(shade) = item
            .stroke
            .as_ref()
            .and_then(|paint| Shade::of(paint, item, self.page))
        {
            self.stroke(item, shade, shown)?;
        }
        Ok(())
    }

    fn fill(&mut self, item: &PathItem, shade: Shade, shown: Rect) -> Result<(), TooMany> {
        let paths = subpaths(&item.segments, self.frame, true);
        let mut paths = paths.iter().peekable();
        while let Some(sides) = paths.next() {
            let Some(rect) = bounds(sides) else {
                continue;
            };
            let (width, height) = (rect.2 - rect.0, rect.3 - rect.1);
            let widest = LINE_WIDTH * self.pt;
            if width.min(height) <= widest {
                // As good as a rectangle where it fills most of its box, its ends
                // mitred, or where it is a dot, round or not.
                let filled = turned_area(sides).abs() / 2.0 >= 0.8 * width * height;
                self.cut_piece(thin(width, height, filled, widest), rect, shade, shown)?;
                continue;
            }
            let Some(rect) = rectangle(sides, SLACK * self.pt) else {
                self.cut_piece(Shape::Mark, rect, shade, shown)?;
                continue;
            };
            // A rectangle in a rectangle is its hole, where the rule leaves it out.
            let hole = paths.peek().and_then(|inner| {
                let hole = rectangle(inner, SLACK * self.pt)?;
                let out = item.even_odd || turned_area(sides) * turned_area(inner) < 0.0;
                (out && covers(rect, hole, 0.0) && hole != rect).then_some(hole)
            });
            match hole {
                Some(hole) => {
                    paths.next();
                    self.ring(rect, hole, shade, shown)?;
                }
                None => self.cut_ground(rect, shade, shown)?,
            }
        }
        Ok(())
    }

    /// The ring between `outer` and `hole`: four lines, or a ground with one let into it
    /// where it is thicker than a line.
    fn ring(&mut self, outer: Rect, hole: Rect, shade: Shade, shown: Rect) -> Result<(), TooMany> {
        let sides = [
            (true, (outer.0, outer.1, outer.2, hole.1)),
            (true, (outer.0, hole.3, outer.2, outer.3)),
            (false, (outer.0, outer.1, hole.0, outer.3)),
            (false, (hole.2, outer.1, outer.2, outer.3)),
        ];
        let thick = |(flat, r): (bool, Rect)| if flat { r.3 - r.1 } else { r.2 - r.0 };
        if sides
            .iter()
            .all(|side| thick(*side) <= LINE_WIDTH * self.pt)
        {
            for (flat, rect) in sides.into_iter().filter(|side| thick(*side) > 0.0) {
                self.cut_piece(Shape::Line { flat }, rect, shade, shown)?;
            }
            return Ok(());
        }
        let at = self.out.grounds.len();
        self.cut_ground(outer, shade, shown)?;
        if self.out.grounds.len() > at {
            if let Some(rect) = cut(hole, shown) {
                self.out.ground(Painted {
                    rect,
                    shade: None,
                    hole_in: Some(at),
                })?;
            }
        }
        Ok(())
    }

    fn stroke(&mut self, item: &PathItem, shade: Shade, shown: Rect) -> Result<(), TooMany> {
        let width = item.page_width().unwrap_or(0.0);
        let half = width / 2.0;
        for sides in subpaths(&item.segments, self.frame, false) {
            // Its corners rounded or not, a rectangle is four lines as long as it is.
            let rounded = sides.iter().any(|side| side.curve);
            if let Some(r) = rounded
                .then(|| rectangle(&sides, SLACK * self.pt))
                .flatten()
            {
                let [low, high] = [r.1, r.3].map(|y| ((r.0, y), (r.2, y)));
                let [left, right] = [r.0, r.2].map(|x| ((x, r.1), (x, r.3)));
                for (from, to) in [low, high, left, right] {
                    self.straight(from, to, half, shade, shown)?;
                }
                continue;
            }
            // What is no line of a subpath is one mark.
            let mut rest: Vec<Side> = Vec::new();
            for side in &sides {
                let (dx, dy) = (
                    (side.to.0 - side.from.0).abs(),
                    (side.to.1 - side.from.1).abs(),
                );
                if side.curve || dx.min(dy) > SLACK * self.pt {
                    rest.push(*side);
                } else {
                    self.straight(side.from, side.to, half, shade, shown)?;
                }
            }
            if let Some(r) = bounds(&rest) {
                let grown = (r.0 - half, r.1 - half, r.2 + half, r.3 + half);
                self.cut_piece(Shape::Mark, grown, shade, shown)?;
            }
        }
        Ok(())
    }

    /// A straight piece of a stroke from `from` to `to`, `half` as wide to either side: a
    /// line, or a bar as good as a filled one where it is wider.
    fn straight(
        &mut self,
        from: (f64, f64),
        to: (f64, f64),
        half: f64,
        shade: Shade,
        shown: Rect,
    ) -> Result<(), TooMany> {
        let r = ordered(from, to);
        let flat = r.2 - r.0 >= r.3 - r.1;
        let rect = if flat {
            let at = (r.1 + r.3) / 2.0;
            (r.0, at - half, r.2, at + half)
        } else {
            let at = (r.0 + r.2) / 2.0;
            (at - half, r.1, at + half, r.3)
        };
        if half * 2.0 > LINE_WIDTH * self.pt {
            return self.cut_ground(rect, shade, shown);
        }
        self.cut_piece(Shape::Line { flat }, rect, shade, shown)
    }

    fn cut_piece(
        &mut self,
        shape: Shape,
        rect: Rect,
        shade: Shade,
        shown: Rect,
    ) -> Result<(), TooMany> {
        match cut(rect, shown) {
            Some(rect) => self.out.piece(shape, rect, shade),
            None => Ok(()),
        }
    }

    fn cut_ground(&mut self, rect: Rect, shade: Shade, shown: Rect) -> Result<(), TooMany> {
        let Some(rect) = cut(rect, shown) else {
            return Ok(());
        };
        if !shade.known {
            // Of no one colour: something is drawn there, and what it lies on is not
            // told by it.
            return self.out.piece(Shape::Mark, rect, shade);
        }
        self.out.ground(Painted {
            rect,
            shade: Some(shade),
            hole_in: None,
        })
    }
}

/// The middle of a rectangle.
pub(super) fn middle(rect: Rect) -> (f64, f64) {
    ((rect.0 + rect.2) / 2.0, (rect.1 + rect.3) / 2.0)
}

impl Ink {
    /// What `page` paints within `crop`, in `frame`, a point being `pt` units of the
    /// page; or that it is more than the `most` shapes of a sort that are read.
    pub fn of(
        page: &VectorPage,
        frame: Frame,
        crop: Rect,
        pt: f64,
        most: usize,
    ) -> Result<Ink, TooMany> {
        let mut reader = Reader {
            page,
            frame,
            crop,
            pt,
            out: Paints {
                most,
                ..Paints::default()
            },
        };
        for item in &page.items {
            reader.item(item)?;
        }
        let Paints {
            pieces, grounds, ..
        } = reader.out;
        let rects: Vec<Rect> = grounds.iter().map(|ground| ground.rect).collect();
        let grounds = shown_grounds(&grounds, &rects);

        // A piece is seen where what is under it is another colour, and it is not
        // covered later: asked at three points along it, for a line may cross several
        // grounds.
        let along = |rect: Rect, share: f64| {
            (
                rect.0 + (rect.2 - rect.0) * share,
                rect.1 + (rect.3 - rect.1) * share,
            )
        };
        let shares = [1.0 / 6.0, 0.5, 5.0 / 6.0];
        let mut queries = Vec::with_capacity(pieces.len() * 6);
        for piece in &pieces {
            for share in shares {
                let (x, y) = along(piece.rect, share);
                queries.push((x, y, piece.after));
                queries.push((x, y, grounds.len()));
            }
        }
        let answers = last_holding(&rects, &queries);
        let seen = |at: usize, piece: &Piece| {
            let of = |n: usize| answers.get(at * 6 + n).copied().flatten();
            let covered = (0..3).filter_map(|n| of(n * 2 + 1)).any(|top| {
                top >= piece.after
                    && grounds
                        .get(top)
                        .is_some_and(|g| g.opaque && covers(g.rect, piece.rect, 0.0))
            });
            let shows = (0..3).any(|n| {
                let under = of(n * 2)
                    .and_then(|g| grounds.get(g))
                    .map_or(WHITE, |g| g.colour);
                !piece.shade.known || differ(piece.shade.over(under), under)
            });
            shows && !covered
        };

        let (mut flat, mut upright, mut marks) = (Vec::new(), Vec::new(), Vec::new());
        for (_, piece) in pieces.iter().enumerate().filter(|(at, p)| seen(*at, p)) {
            let (x0, y0, x1, y1) = piece.rect;
            let along = Line {
                from: x0,
                to: x1,
                lo: y0,
                hi: y1,
            };
            let across = Line {
                from: y0,
                to: y1,
                lo: x0,
                hi: x1,
            };
            match piece.shape {
                Shape::Line { flat: true } => flat.push(along),
                Shape::Line { flat: false } => upright.push(across),
                Shape::Dot => {
                    flat.push(along);
                    upright.push(across);
                }
                Shape::Mark => marks.push(piece.rect),
            }
        }
        let (flat, thick) = merged(flat, pt);
        marks.extend(thick.iter().map(|l| (l.from, l.lo, l.to, l.hi)));
        let (upright, thick) = merged(upright, pt);
        marks.extend(thick.iter().map(|l| (l.lo, l.from, l.hi, l.to)));
        Ok(Ink {
            flat,
            upright,
            grounds,
            marks,
        })
    }

    /// The colour of the page at each of `points`, whatever lines and marks are there.
    pub fn colours(&self, points: &[(f64, f64)]) -> Vec<Colour> {
        let rects: Vec<Rect> = self.grounds.iter().map(|ground| ground.rect).collect();
        let queries: Vec<(f64, f64, usize)> =
            points.iter().map(|(x, y)| (*x, *y, rects.len())).collect();
        last_holding(&rects, &queries)
            .into_iter()
            .map(|at| {
                at.and_then(|at| self.grounds.get(at))
                    .map_or(WHITE, |ground| ground.colour)
            })
            .collect()
    }
}

/// The grounds with the colour each shows over the one it lies on, which is the last
/// painted before it over its middle.
fn shown_grounds(painted: &[Painted], rects: &[Rect]) -> Vec<Ground> {
    let queries: Vec<(f64, f64, usize)> = painted
        .iter()
        .enumerate()
        .map(|(at, ground)| {
            let (x, y) = middle(ground.rect);
            (x, y, ground.hole_in.unwrap_or(at))
        })
        .collect();
    let mut out: Vec<Ground> = Vec::with_capacity(painted.len());
    for (ground, under) in painted.iter().zip(last_holding(rects, &queries)) {
        let under = under
            .and_then(|at| out.get(at))
            .map_or(WHITE, |ground| ground.colour);
        out.push(Ground {
            rect: ground.rect,
            colour: ground.shade.map_or(under, |shade| shade.over(under)),
            // Through a hole shows what was there before.
            opaque: ground.shade.is_some_and(Shade::opaque),
        });
    }
    out
}

/// The lines `pieces` make, and what they make that is thicker than a line: pieces
/// whose ink touches or nearly does across their length, and which overlap along it or
/// follow each other closely, are one, and so is a row of dots.
fn merged(mut pieces: Vec<Line>, pt: f64) -> (Vec<Line>, Vec<Line>) {
    /// Pieces that are one so far, and the length of the last of them.
    #[derive(Clone, Copy)]
    struct Run {
        line: Line,
        last: f64,
    }

    let (mut lines, mut thick) = (Vec::new(), Vec::new());
    let mut finished = |run: Run| {
        let line = run.line;
        if line.hi - line.lo > LINE_WIDTH * pt {
            // As high as it is wide or higher: no line, whatever it was made of.
            thick.push(line);
        } else if line.length() >= SHORTEST * pt {
            lines.push(line);
        }
    };
    crate::sort::by(&mut pieces, |a, b| {
        let order = a.from.total_cmp(&b.from).then(a.lo.total_cmp(&b.lo));
        order.then(a.to.total_cmp(&b.to))
    });
    // The runs that may go on, by where they begin across. No two of them touch, since
    // two that did were made one, so they are in order of where they end across too.
    let mut open: BTreeMap<u64, Run> = BTreeMap::new();
    for piece in pieces {
        let mut run = Run {
            line: piece,
            last: piece.length(),
        };
        let reach = key(piece.hi + SLACK * pt);
        loop {
            let near = open
                .range(..=reach)
                .next_back()
                .map(|(at, run)| (*at, *run));
            let Some((at, other)) = near.filter(|(_, r)| r.line.hi >= piece.lo - SLACK * pt) else {
                break;
            };
            open.remove(&at);
            let dots = other.last.max(piece.length());
            let gap = if dots <= LINE_WIDTH * pt {
                (GAP * pt).max(DOT_GAP * dots)
            } else {
                GAP * pt
            };
            if piece.from - other.line.to > gap {
                finished(other);
                continue;
            }
            run.line = Line {
                from: run.line.from.min(other.line.from),
                to: run.line.to.max(other.line.to),
                lo: run.line.lo.min(other.line.lo),
                hi: run.line.hi.max(other.line.hi),
            };
        }
        open.insert(key(run.line.lo), run);
    }
    for run in open.into_values() {
        finished(run);
    }
    let by_place = |a: &Line, b: &Line| {
        let order = a.lo.total_cmp(&b.lo).then(a.from.total_cmp(&b.from));
        order.then(a.to.total_cmp(&b.to))
    };
    crate::sort::by(&mut lines, by_place);
    crate::sort::by(&mut thick, by_place);
    (lines, thick)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(from: f64, to: f64, lo: f64, hi: f64) -> Line {
        Line { from, to, lo, hi }
    }

    #[test]
    fn pieces_that_touch_are_one_line_and_strips_are_none() {
        // The border two cells share, drawn by each; a line in two pieces; a row of dots.
        let cells = [line(0.0, 50.0, 9.75, 10.25), line(0.0, 50.0, 10.0, 10.5)];
        assert_eq!(
            merged(cells.to_vec(), 1.0),
            (vec![line(0.0, 50.0, 9.75, 10.5)], vec![])
        );
        let pieces = [line(50.5, 90.0, 0.0, 1.0), line(0.0, 50.0, 0.0, 1.0)];
        assert_eq!(merged(pieces.to_vec(), 1.0).0, [line(0.0, 90.0, 0.0, 1.0)]);
        let apart = [line(53.0, 90.0, 0.0, 1.0), line(0.0, 50.0, 0.0, 1.0)];
        assert_eq!(merged(apart.to_vec(), 1.0).0.len(), 2);
        let dots: Vec<Line> = (0..20)
            .map(|n| f64::from(n) * 3.0)
            .map(|x| line(x, x + 1.0, 4.0, 5.0))
            .collect();
        assert_eq!(merged(dots, 1.0).0, [line(0.0, 58.0, 4.0, 5.0)]);
        // A shade painted in strips.
        let strips: Vec<Line> = (0..20)
            .map(|n| line(0.0, 80.0, f64::from(n), f64::from(n) + 1.0))
            .collect();
        assert_eq!(
            merged(strips, 1.0),
            (vec![], vec![line(0.0, 80.0, 0.0, 20.0)])
        );
    }

    #[test]
    fn a_short_tick_is_a_line_and_a_dot_is_of_either_axis() {
        assert_eq!(thin(0.5, 3.0, true, 4.0), Shape::Line { flat: false });
        assert_eq!(thin(3.0, 0.5, true, 4.0), Shape::Line { flat: true });
        assert_eq!(thin(1.0, 1.0, true, 4.0), Shape::Dot);
        // A round one fills less of its box.
        assert_eq!(thin(1.2, 1.0, false, 4.0), Shape::Dot);
        assert_eq!(thin(3.0, 0.5, false, 4.0), Shape::Mark);
        assert_eq!(thin(4.0, 40.0, false, 4.0), Shape::Mark);
    }

    #[test]
    fn a_rectangle_is_one_with_its_corners_rounded_and_a_circle_is_none() {
        let side = |from, to, curve| Side { from, to, curve };
        let plain = [
            side((0.0, 0.0), (40.0, 0.0), false),
            side((40.0, 0.0), (40.0, 20.0), false),
            side((40.0, 20.0), (0.0, 20.0), false),
            side((0.0, 20.0), (0.0, 0.0), false),
        ];
        assert_eq!(rectangle(&plain, 0.5), Some((0.0, 0.0, 40.0, 20.0)));
        assert_eq!(rectangle(&plain[..3], 0.5), None);
        let rounded = [
            side((3.0, 0.0), (37.0, 0.0), false),
            side((37.0, 0.0), (40.0, 3.0), true),
            side((40.0, 3.0), (40.0, 17.0), false),
            side((40.0, 17.0), (37.0, 20.0), true),
            side((37.0, 20.0), (3.0, 20.0), false),
            side((3.0, 20.0), (0.0, 17.0), true),
            side((0.0, 17.0), (0.0, 3.0), false),
            side((0.0, 3.0), (3.0, 0.0), true),
        ];
        assert_eq!(rectangle(&rounded, 0.5), Some((0.0, 0.0, 40.0, 20.0)));
        let circle = [
            side((10.0, 0.0), (20.0, 10.0), true),
            side((20.0, 10.0), (10.0, 20.0), true),
            side((10.0, 20.0), (0.0, 10.0), true),
            side((0.0, 10.0), (10.0, 0.0), true),
        ];
        assert_eq!(rectangle(&circle, 0.5), None);
        let slanted = [
            side((0.0, 0.0), (40.0, 0.0), false),
            side((40.0, 0.0), (50.0, 20.0), false),
            side((50.0, 20.0), (0.0, 20.0), false),
            side((0.0, 20.0), (0.0, 0.0), false),
        ];
        assert_eq!(rectangle(&slanted, 0.5), None);
    }
}
