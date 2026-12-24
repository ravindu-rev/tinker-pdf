//! The annotations that are their points: a line (12.5.6.7), a polygon and a
//! polyline (12.5.6.9) and an ink path (12.5.6.13), with Table 176's endings.

use std::collections::HashSet;

use crate::object::{Dict, Object};
use crate::pages::Rect;
use crate::resolve::Resolve;

use super::caption::Caption;
use super::cloud::{self, Cloud};
use super::entries::{
    border_width, color_of, followed_once, number_of, numbers_in, numbers_of, points_of,
    stroke_color_of, Malformed, ANY,
};
use super::extent::{painted, Extent};
use super::paint::{circle, contrast, op, set_up, unit, Paint, Point};
use super::track::Track;
use super::Look;

/// `tan 30°`, the half-angle of an arrowhead, written out so that drawing one
/// calls no transcendental function (ruling 4).
pub(super) const TAN_30: f64 = 0.577_350_269_189_625_8;

/// `cos 60°` and `sin 60°`, the slash's angle from the line.
pub(super) const COS_60: f64 = 0.5;

pub(super) const SIN_60: f64 = 0.866_025_403_784_438_6;

/// One end of a line, polyline or callout (12.5.6.7 Table 176).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Ending {
    None,
    Square,
    Circle,
    Diamond,
    OpenArrow,
    ClosedArrow,
    Butt,
    ROpenArrow,
    RClosedArrow,
    Slash,
}

impl Ending {
    /// The ending Table 176 names, or `None` for a name it does not list.
    pub(super) fn from_name(name: &[u8]) -> Option<Ending> {
        Some(match name {
            b"None" => Ending::None,
            b"Square" => Ending::Square,
            b"Circle" => Ending::Circle,
            b"Diamond" => Ending::Diamond,
            b"OpenArrow" => Ending::OpenArrow,
            b"ClosedArrow" => Ending::ClosedArrow,
            b"Butt" => Ending::Butt,
            b"ROpenArrow" => Ending::ROpenArrow,
            b"RClosedArrow" => Ending::RClosedArrow,
            b"Slash" => Ending::Slash,
            _ => return None,
        })
    }

    /// The endings Table 176 fills with the interior colour.
    pub(super) fn is_closed(self) -> bool {
        matches!(
            self,
            Ending::Square
                | Ending::Circle
                | Ending::Diamond
                | Ending::ClosedArrow
                | Ending::RClosedArrow
        )
    }

    /// How far back along its line from the point the ending goes, `half` being
    /// half of its size.
    fn depth(self, half: f64) -> f64 {
        match self {
            Ending::Square | Ending::Circle | Ending::Diamond => half,
            Ending::OpenArrow | Ending::ClosedArrow => 2.0 * half,
            Ending::Slash => half * COS_60,
            Ending::None | Ending::Butt | Ending::ROpenArrow | Ending::RClosedArrow => 0.0,
        }
    }
}

/// Half of an ending's size: three times its line's width, and never less than
/// three units.
fn half_of(paint: &Paint) -> f64 {
    3.0 * paint.width.max(1.0)
}

/// `/LE` (Tables 175 and 178): the endings at the first and the last point,
/// `None` at both when it is absent. Anything but an array of two names
/// Table 176 lists is [`Malformed`]: an ending is a decoration, but an arrow
/// left off a line that asked for one is a different line.
pub(super) fn endings_of(doc: &dyn Resolve, dict: &Dict) -> Result<(Ending, Ending), Malformed> {
    let value = doc.resolve_key(dict, doc.intern(b"LE"));
    if value.is_null() {
        return Ok((Ending::None, Ending::None));
    }
    let ending = |item: &Object| {
        doc.resolve(item)
            .as_name()
            .and_then(|name| doc.name_bytes(name))
            .and_then(|name| Ending::from_name(&name))
            .ok_or(Malformed)
    };
    match value.as_array().ok_or(Malformed)? {
        [first, last] => Ok((ending(first)?, ending(last)?)),
        _ => Err(Malformed),
    }
}

/// Draws one line ending at `at`, where `out_dir` is the unit vector pointing
/// away from the line — along it at the last point, back along it at the
/// first.
///
/// Table 176 says what each ending is and nothing about its size. Here every
/// one is sized from the line's width, three times it (and never less than
/// three units) from the point to the shape's edge, so a heavier line has a
/// heavier arrowhead: a square or circle six widths across, an arrowhead six
/// widths long, a butt or slash six widths from end to end. `line` is the
/// line's own direction, from its first point to its last, which a slash is
/// measured from at both ends.
pub(super) fn ending(
    out: &mut Vec<u8>,
    kind: Ending,
    at: Point,
    out_dir: Point,
    line: Point,
    paint: &Paint,
) {
    // What paints this ending: a closed one is filled, stroked or both, an
    // open one only stroked. One with nothing to paint writes nothing, since
    // an unpainted path would be painted by whatever operator came next.
    let paint_with: &[u8] = match (kind, kind.is_closed()) {
        (Ending::None, _) => return,
        (_, true) => match paint.closed() {
            Some(operator) => operator,
            None => return,
        },
        (_, false) if paint.strokes() => b"S\n",
        (_, false) => return,
    };
    let half = half_of(paint);
    let (ux, uy) = out_dir;
    // The normal, a quarter turn counter-clockwise of the outward direction.
    let (nx, ny) = (-uy, ux);
    let (x, y) = at;
    match kind {
        Ending::None => {}
        Ending::Square => {
            op(out, &[x + half * (ux + nx), y + half * (uy + ny)], b"m");
            op(out, &[x + half * (-ux + nx), y + half * (-uy + ny)], b"l");
            op(out, &[x + half * (-ux - nx), y + half * (-uy - ny)], b"l");
            op(out, &[x + half * (ux - nx), y + half * (uy - ny)], b"l");
            out.extend_from_slice(b"h\n");
        }
        Ending::Circle => circle(out, x, y, half),
        Ending::Diamond => {
            op(out, &[x + half * ux, y + half * uy], b"m");
            op(out, &[x + half * nx, y + half * ny], b"l");
            op(out, &[x - half * ux, y - half * uy], b"l");
            op(out, &[x - half * nx, y - half * ny], b"l");
            out.extend_from_slice(b"h\n");
        }
        Ending::OpenArrow | Ending::ClosedArrow | Ending::ROpenArrow | Ending::RClosedArrow => {
            // The tip is the point; the two back corners are an arrowhead's
            // length behind it — back along the line for an arrow, outward
            // past the point for a reversed one — and spread at thirty
            // degrees either side.
            let back = if matches!(kind, Ending::OpenArrow | Ending::ClosedArrow) {
                -2.0 * half
            } else {
                2.0 * half
            };
            let spread = 2.0 * half * TAN_30;
            op(
                out,
                &[x + back * ux + spread * nx, y + back * uy + spread * ny],
                b"m",
            );
            op(out, &[x, y], b"l");
            op(
                out,
                &[x + back * ux - spread * nx, y + back * uy - spread * ny],
                b"l",
            );
            if kind.is_closed() {
                out.extend_from_slice(b"h\n");
            }
        }
        Ending::Butt => {
            op(out, &[x + half * nx, y + half * ny], b"m");
            op(out, &[x - half * nx, y - half * ny], b"l");
        }
        Ending::Slash => {
            // Thirty degrees clockwise of the perpendicular is sixty degrees
            // counter-clockwise of the line itself.
            let (lx, ly) = line;
            let (sx, sy) = (lx * COS_60 - ly * SIN_60, lx * SIN_60 + ly * COS_60);
            op(out, &[x + half * sx, y + half * sy], b"m");
            op(out, &[x - half * sx, y - half * sy], b"l");
        }
    }
    out.extend_from_slice(paint_with);
}

/// A line annotation (12.5.6.7): `/L` from its first point to its last, in
/// `/C` at the `/BS` width and dash, with `/LE`'s endings filled with `/IC`,
/// and, when `/LL` is not zero, the leader lines of Figure 60.
///
/// `/LL` is the leader lines' length, measured from `/LLO` past each point —
/// clockwise of the line's direction when positive — and the line proper is
/// drawn between their far ends, `/LLE` short of where they stop; with no
/// leader lines, `/LLO` — the gap before they begin — has nothing to offset,
/// and the line proper is `/L`. `/Cap`'s caption is in the line proper, which is
/// not drawn behind it, or on top of it.
///
/// `/L` must be four finite numbers, and `/LLE` and `/LLO` at least zero
/// (Table 175); anything else declines the line ([`Malformed`]).
pub(super) fn line(doc: &dyn Resolve, annotation: &Dict, look: &mut Look) -> Option<()> {
    let points = numbers_of(doc, annotation, b"L", 4).ok()??;
    let &[x1, y1, x2, y2] = points.as_slice() else {
        return None;
    };
    let along = unit(x2 - x1, y2 - y1)?;
    let paint = Paint {
        stroke: stroke_color_of(doc, annotation).ok()?,
        fill: color_of(doc, annotation, b"IC").ok()?,
        width: border_width(doc, annotation).ok()?,
    };
    let (first, last) = endings_of(doc, annotation).ok()?;
    let fills_an_end = paint.fill.is_some() && (first.is_closed() || last.is_closed());
    let caption = Caption::of(doc, annotation, paint.stroke).ok()?;
    if !paint.strokes() && !fills_an_end && caption.is_none() {
        return None;
    }

    let leader = number_of(doc, annotation, b"LL").ok()?.unwrap_or(0.0);
    let extension = number_of(doc, annotation, b"LLE").ok()?.unwrap_or(0.0);
    let offset = number_of(doc, annotation, b"LLO").ok()?.unwrap_or(0.0);
    if extension < 0.0 || offset < 0.0 {
        return None;
    }
    // Clockwise of the direction of travel, for a positive /LL.
    let side = if leader < 0.0 { -1.0 } else { 1.0 };
    let (cx, cy) = (along.1 * side, -along.0 * side);
    let reach = if leader == 0.0 {
        0.0
    } else {
        offset + leader.abs()
    };
    let (p1, p2) = (
        (x1 + cx * reach, y1 + cy * reach),
        (x2 + cx * reach, y2 + cy * reach),
    );

    let length = ((p2.0 - p1.0) * (p2.0 - p1.0) + (p2.1 - p1.1) * (p2.1 - p1.1)).sqrt();
    let half = half_of(&paint);
    let ends = first.depth(half) + last.depth(half);
    let caption = caption
        .as_ref()
        .map(|caption| caption.on(p1, along, length, paint.width, ends));

    let out = &mut look.out;
    let dashed = set_up(doc, annotation, &paint, out)?;
    if paint.strokes() {
        if leader != 0.0 {
            let far = reach + extension;
            for (x, y) in [(x1, y1), (x2, y2)] {
                op(out, &[x + cx * offset, y + cy * offset], b"m");
                op(out, &[x + cx * far, y + cy * far], b"l");
            }
        }
        let gap = caption.as_ref().and_then(|caption| caption.gap);
        for (from, to) in outside(gap, (p1, p2), along, length) {
            op(out, &[from.0, from.1], b"m");
            op(out, &[to.0, to.1], b"l");
        }
        out.extend_from_slice(b"S\n");
    }
    // The endings are drawn solid whatever the line is: a dashed arrowhead
    // is a broken one.
    if dashed {
        out.extend_from_slice(b"[] 0 d\n");
    }
    ending(out, first, p1, (-along.0, -along.1), along, &paint);
    ending(out, last, p2, along, along, &paint);
    if let Some(caption) = caption {
        caption.write(doc, look)?;
    }
    Some(())
}

/// How far a line goes: its two points and what is drawn of it.
pub(super) fn line_extent(doc: &dyn Resolve, annotation: &Dict) -> Option<Extent> {
    let ends = points_of(&numbers_of(doc, annotation, b"L", 4).ok()??).ok()?;
    let mut extent = Extent::of(ends);
    let mut look = Look::default();
    if line(doc, annotation, &mut look).is_some() {
        extent.join(painted(&look.out));
        extent.join(Extent::of(look.lettered));
    }
    Some(extent)
}

/// What is left of a line, `length` long in the direction `along`, outside a gap
/// given by how far from its start it begins and ends: all of it where there is
/// none or it is off the line's ends.
fn outside(
    gap: Option<(f64, f64)>,
    (start, end): (Point, Point),
    along: Point,
    length: f64,
) -> impl Iterator<Item = (Point, Point)> {
    let at = |far: f64| (start.0 + far * along.0, start.1 + far * along.1);
    let (before, after) = match gap {
        Some((from, to)) if from < length && to > 0.0 => (
            (from > 0.0).then(|| (start, at(from))),
            (to < length).then(|| (at(to), end)),
        ),
        _ => (Some((start, end)), None),
    };
    before.into_iter().chain(after)
}

/// The path a polygon or a polyline follows: its `/Path` (ISO 32000-2), where it
/// has one, "in which case" its `/Vertices` "shall be ignored", and its
/// `/Vertices` joined by straight lines where it has none. `None` where it has
/// neither.
///
/// [`Malformed`]: a `/Path` [`Track::of_path`] refuses, and `/Vertices` that are not
/// an even count of finite numbers.
pub(super) fn track_of(doc: &dyn Resolve, annotation: &Dict) -> Result<Option<Track>, Malformed> {
    if let Some(track) = Track::of_path(doc, annotation)? {
        return Ok(Some(track));
    }
    let vertices = numbers_of(doc, annotation, b"Vertices", ANY)?.unwrap_or_default();
    Ok(Track::through(&points_of(&vertices)?))
}

/// A polygon or a polyline (12.5.6.9): its path ([`track_of`]) in `/C` at the
/// `/BS` width and dash — closed and filled with `/IC` for a polygon, in a cloud
/// where `/BE` says so; open for a polyline, with `/LE`'s endings where it starts
/// and ends and `/IC` filling only the closed ones (Table 178: "the polygon's (or
/// polyline's line endings)").
///
/// An absent `/C` strokes black, as a line's does — the outline is what a
/// polygon is, where a square's border is optional. A path that goes nowhere —
/// fewer than two distinct vertices — draws nothing, and a malformed one declines
/// the shape.
///
/// One that is a dimension ([`Caption::of_dimension`]) has its caption over it: a
/// polyline on top of its longest side and a polygon in its middle, in the outline's
/// colour or, over an interior, in the one that shows on that.
pub(super) fn polygon(
    doc: &dyn Resolve,
    annotation: &Dict,
    rect: Rect,
    look: &mut Look,
    closed: bool,
) -> Option<()> {
    let track = track_of(doc, annotation).ok()??;
    let start = track.leaves()?;
    let paint = Paint {
        stroke: stroke_color_of(doc, annotation).ok()?,
        fill: color_of(doc, annotation, b"IC").ok()?,
        width: border_width(doc, annotation).ok()?,
    };
    let interior = paint.fill.filter(|_| closed);
    let ink = interior.map_or(paint.stroke, |interior| Some(contrast(Some(interior))));
    let caption = Caption::of_dimension(doc, annotation, ink).ok()?;
    let (first_end, last_end) = if closed {
        (Ending::None, Ending::None)
    } else {
        endings_of(doc, annotation).ok()?
    };
    let painter = if closed {
        paint.closed()
    } else {
        paint.strokes().then_some(&b"S\n"[..])
    };
    let fills_an_end = paint.fill.is_some() && (first_end.is_closed() || last_end.is_closed());
    if painter.is_none() && !fills_an_end && caption.is_none() {
        return None;
    }

    // Table 178: `/BE` is a polygon's alone.
    let cloud = if closed {
        Cloud::of(doc, annotation, rect, paint.width).ok()?
    } else {
        None
    };

    let out = &mut look.out;
    let dashed = set_up(doc, annotation, &paint, out)?;
    if let Some(painter) = painter {
        match cloud {
            Some(cloud) => cloud.track(out, &track),
            None => {
                track.write(out);
                if closed {
                    out.extend_from_slice(b"h\n");
                }
            }
        }
        out.extend_from_slice(painter);
    }
    if !closed {
        if dashed {
            out.extend_from_slice(b"[] 0 d\n");
        }
        let (at, back) = (track.start(), (-start.0, -start.1));
        ending(out, first_end, at, back, start, &paint);
        let end = track.arrives()?;
        ending(out, last_end, track.end(), end, end, &paint);
    }
    if let Some(caption) = caption {
        let placed = if closed {
            caption.about(track.middle())
        } else {
            caption.over(&track.longest_side(), paint.width)
        };
        placed.write(doc, look)?;
    }
    Some(())
}

/// How far a polygon or a polyline goes: the points of its path and what is drawn
/// of it, and round a polygon the cloud its border is.
pub(super) fn polygon_extent(doc: &dyn Resolve, annotation: &Dict, closed: bool) -> Option<Extent> {
    let track = track_of(doc, annotation).ok()??;
    let room = if closed {
        let width = border_width(doc, annotation).ok()?;
        cloud::room(doc, annotation, &track, width).ok()?
    } else {
        None
    };
    let mut extent = room.unwrap_or_else(|| Extent::of(track.outline().0));
    // The rectangle is a cloud's alone.
    let anywhere = extent.rect()?;
    let mut look = Look::default();
    if polygon(doc, annotation, anywhere, &mut look, closed).is_some() {
        if room.is_none() {
            extent.join(painted(&look.out));
        }
        extent.join(Extent::of(look.lettered));
    }
    Some(extent)
}

/// `/InkList` (12.5.6.13 Table 182): one path per element, each an array of
/// alternating x and y coordinates.
///
/// A path written as a reference is followed once: a second reference to
/// the same array, or to another reference to it, is the same path again, and
/// skipping it keeps what a small file can ask for to what it holds —
/// `[5 0 R 5 0 R ...]` would otherwise draw one large array as many times as
/// the list names it, and under `/CA` a stroke drawn twice over itself is
/// darker than one.
///
/// A list that is not an array, or holds a path that is not an even count
/// of finite numbers, is [`Malformed`]; an empty path draws nothing.
pub(super) fn ink_paths(doc: &dyn Resolve, dict: &Dict) -> Result<Vec<Vec<Point>>, Malformed> {
    let list = doc.resolve_key(dict, doc.intern(b"InkList"));
    if list.is_null() {
        return Ok(Vec::new());
    }
    let mut followed = HashSet::new();
    let mut paths = Vec::new();
    for item in list.as_array().ok_or(Malformed)? {
        let Some(path) = followed_once(doc, item, &mut followed)? else {
            continue;
        };
        let points = points_of(&numbers_in(doc, &path, ANY)?)?;
        if !points.is_empty() {
            paths.push(points);
        }
    }
    Ok(paths)
}

/// An ink annotation (12.5.6.13): each of `/InkList`'s paths, or ISO 32000-2's
/// `/Path` in the place of them all, stroked in `/C` at the `/BS` width and dash.
///
/// Table 182 leaves how the points are joined to the implementation —
/// "straight lines or curves" — and this joins them with straight lines,
/// which go through every point the pen recorded, with round caps and
/// joins, the shape a pen leaves; a path of one point is a dot. An absent
/// `/C` strokes black, as a line's does.
pub(super) fn ink(doc: &dyn Resolve, annotation: &Dict, out: &mut Vec<u8>) -> Option<()> {
    let paths = scrawl(doc, annotation).ok()?;
    let paint = Paint {
        stroke: stroke_color_of(doc, annotation).ok()?,
        fill: None,
        width: border_width(doc, annotation).ok()?,
    };
    if paths.is_empty() || !paint.strokes() {
        return None;
    }
    set_up(doc, annotation, &paint, out)?;
    out.extend_from_slice(b"1 J\n1 j\n");
    for path in paths {
        path.write(out);
        if path.is_a_point() {
            // 8.5.3.2: a subpath of no length is a dot under round caps.
            let (x, y) = path.start();
            op(out, &[x, y], b"l");
        }
    }
    out.extend_from_slice(b"S\n");
    Some(())
}

/// How far an ink annotation goes: its points and the strokes through them.
pub(super) fn ink_extent(doc: &dyn Resolve, annotation: &Dict) -> Option<Extent> {
    let mut extent = Extent::default();
    for path in scrawl(doc, annotation).ok()? {
        extent.join(Extent::of(path.outline().0));
    }
    let mut out = Vec::new();
    if ink(doc, annotation, &mut out).is_some() {
        extent.join(painted(&out));
    }
    Some(extent)
}

/// The paths an ink annotation follows: its `/Path`, or `/InkList`'s.
fn scrawl(doc: &dyn Resolve, annotation: &Dict) -> Result<Vec<Track>, Malformed> {
    if let Some(track) = Track::of_path(doc, annotation)? {
        return Ok(vec![track]);
    }
    let paths = ink_paths(doc, annotation)?;
    Ok(paths
        .iter()
        .filter_map(|points| Track::through(points))
        .collect())
}
