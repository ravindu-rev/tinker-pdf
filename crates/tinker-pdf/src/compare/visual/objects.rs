//! What two pages draw, thing by thing ([`crate::VisualOptions::objects`]).
//!
//! The objects of the pages' content ([`crate::page_objects`]) are taken apart into **parts**
//! ([`drawn`]): the glyphs of a run of text that have something to see, the subpaths of a path,
//! and an image or a shading as one. A part is what it is, a glyph's text or a subpath's
//! operators, and where its points are on the two pages, laid on each other as their pictures
//! are.
//!
//! First every part is looked for that both pages have at one place, whichever objects it is of:
//! into how many strings a line is written, or a drawing into how many paths, is nothing to see.
//! An object at least half of whose parts are found so **is where it was**, and what is not of
//! it is told in pieces, each of parts that follow each other and are no further apart than
//! [`crate::VisualOptions::gap`]. Any other object is one piece.
//!
//! Then a piece of the old page and one of the new that have one shape and look alike
//! ([`looks`]) are one thing that was moved. Where one could be several, it is what has been
//! moved as others have, and else the next of them. Every piece left is only on its own page.
//!
//! A part both pages have at one place that does not look alike on the two is altered.
//!
//! What is looked for is looked up ([`Index`]), by what it is and by where it is or how large, so
//! all of it costs what the two pages draw. What is looked up in one place is then looked at one
//! by one, and no more than [`MOST_COMPARED`] points of it in each round: past that, what was not
//! found is told as gone and as new.

mod drawn;
mod looks;

use std::collections::HashMap;

use super::{Compared, Shift};
use crate::page_objects::ObjectId;
use crate::Page;
use drawn::{Drawn, Part, Sheets};
use looks::Looks;

/// A place in points to the right of the upper left corner of the old page as it is shown, and
/// down from it.
type Point = (f64, f64);

/// Four sides there: the left one, the top, the right one and the bottom.
type Sides = (f64, f64, f64, f64);

/// How far a point may be from where it was and be there still, in points of the page: as much as
/// two files are apart that round their numbers to a tenth of a point.
const NEAR: f64 = 0.05;

/// How far off a page may be laid, in pixels, where its place was found from its picture.
const OFF: f64 = 0.125;

/// How wide the cells are that places and sizes are looked up by, in points.
const CELL: f64 = 0.5;

/// The most points that are compared in a round over the pages: a page of a drawing has a
/// million, and each is compared once where the two are alike.
const MOST_COMPARED: usize = 1 << 26;

/// How many points something counts as that is compared, beside its own: what it takes to look
/// at how it is painted.
const EACH_COMPARED: usize = 16;

/// The most ways that things are moved in, all of them alike, that are looked for.
const MOST_WAYS: usize = 16;

/// What two pages draw that is not the same on both ([`crate::VisualOptions::objects`]).
///
/// What was drawn otherwise, and not only where it looks so:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, VisualObjectChange, VisualObjects, VisualOptions};
/// # let plan = |doors: &[f64]| {
/// #     let mut builder = DocumentBuilder::new();
/// #     builder.add_page(100.0, 80.0, |page| {
/// #         page.fill_rect(10.0, 10.0, 80.0, 4.0, 0.0);
/// #         for x in doors {
/// #             page.fill_rect(*x, 14.0, 6.0, 20.0, 0.5);
/// #         }
/// #     });
/// #     Document::open(builder.finish())
/// # };
/// # let (old, new) = (plan(&[20.0])?, plan(&[60.0])?);
/// # let (old, new) = (old.page(0).ok_or("no page")?, new.page(0).ok_or("no page")?);
/// let options = VisualOptions { objects: true, ..VisualOptions::default() };
/// let VisualObjects { changes, unread, .. } =
///     old.compare_visually(&new, &options).objects.ok_or("not asked for")?;
/// assert_eq!((changes.len(), unread), (1, 0));
/// assert_eq!(changes[0].change, VisualObjectChange::Moved);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct VisualObjects {
    /// What is not the same, from the top down and then from the left.
    pub changes: Vec<VisualObject>,
    /// How many objects of the two pages were not compared, for one of them drawing more than is
    /// read of a page ([`crate::page_objects::PageObjects::kept`]).
    pub unread: usize,
}

/// Something that two pages do not both draw as the other does.
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, VisualObject, VisualObjectKind, VisualOptions};
/// # let plan = |doors: &[f64]| {
/// #     let mut builder = DocumentBuilder::new();
/// #     builder.add_page(100.0, 80.0, |page| {
/// #         page.fill_rect(10.0, 10.0, 80.0, 4.0, 0.0);
/// #         for x in doors {
/// #             page.fill_rect(*x, 14.0, 6.0, 20.0, 0.5);
/// #         }
/// #     });
/// #     Document::open(builder.finish())
/// # };
/// # let (old, new) = (plan(&[20.0])?, plan(&[60.0])?);
/// # let (old, new) = (old.page(0).ok_or("no page")?, new.page(0).ok_or("no page")?);
/// let options = VisualOptions { objects: true, ..VisualOptions::default() };
/// let objects = old.compare_visually(&new, &options).objects.ok_or("not asked for")?;
/// // How far a door was moved, in points.
/// let door: &VisualObject = &objects.changes[0];
/// assert_eq!(door.kind, VisualObjectKind::Path);
/// let (was, is) = (door.old.as_ref().ok_or("new")?, door.new.as_ref().ok_or("gone")?);
/// assert_eq!(is.rect.0 - was.rect.0, 40.0);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct VisualObject {
    /// What it is.
    pub kind: VisualObjectKind,
    /// What became of it.
    pub change: VisualObjectChange,
    /// Where the old page has it; `None` for what is only on the new one.
    pub old: Option<VisualObjectPlace>,
    /// Where the new page has it; `None` for what is only on the old one.
    pub new: Option<VisualObjectPlace>,
}

/// What is drawn on a page that another does not draw so.
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, VisualObjectKind, VisualOptions};
/// # let page = |said: &str| {
/// #     let mut builder = DocumentBuilder::new();
/// #     builder.add_base_font(b"F", b"Helvetica");
/// #     builder.add_page(200.0, 80.0, |page| page.text(b"F", 12.0, 20.0, 40.0, said));
/// #     Document::open(builder.finish())
/// # };
/// # let (old, new) = (page("Kitchen")?, page("Pantry")?);
/// # let (old, new) = (old.page(0).ok_or("no page")?, new.page(0).ok_or("no page")?);
/// // The names of rooms that a plan has not any more.
/// let options = VisualOptions { objects: true, ..VisualOptions::default() };
/// let changes = old.compare_visually(&new, &options).objects.ok_or("not asked for")?.changes;
/// let names = changes.iter().filter(|one| one.new.is_none()).filter_map(|one| match &one.kind {
///     VisualObjectKind::Text(name) => Some(name.as_str()),
///     _ => None,
/// });
/// assert_eq!(names.collect::<Vec<_>>(), ["Kitchen"]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum VisualObjectKind {
    /// A path, or some of its subpaths.
    Path,
    /// Text: the run, or what of it is not the same.
    Text(String),
    /// An image.
    Image,
    /// A shading painted over all that its clip lets through.
    Shading,
}

/// What became of something from one page to the other.
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, VisualObjectChange, VisualOptions};
/// # let plan = |grey: f64| {
/// #     let mut builder = DocumentBuilder::new();
/// #     builder.add_page(100.0, 80.0, |page| page.fill_rect(10.0, 10.0, 80.0, 4.0, grey));
/// #     Document::open(builder.finish())
/// # };
/// # let (old, new) = (plan(0.0)?, plan(0.5)?);
/// # let (old, new) = (old.page(0).ok_or("no page")?, new.page(0).ok_or("no page")?);
/// // A wall that is where it was, and is drawn in grey now.
/// let options = VisualOptions { objects: true, ..VisualOptions::default() };
/// let changes = old.compare_visually(&new, &options).objects.ok_or("not asked for")?.changes;
/// assert_eq!(changes[0].change, VisualObjectChange::Altered);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum VisualObjectChange {
    /// Only the new page has it.
    Added,
    /// Only the old page has it.
    Removed,
    /// Both have it, at two places.
    Moved,
    /// Both have it at one place and of one shape, and do not paint it alike: in another
    /// colour or opacity, with other lines or in another font, another picture, or with more or
    /// less of it cut off.
    Altered,
}

/// Where a page has something that another does not have so.
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, VisualObjectPlace, VisualOptions};
/// # let plan = |doors: &[f64]| {
/// #     let mut builder = DocumentBuilder::new();
/// #     builder.add_page(100.0, 80.0, |page| {
/// #         page.fill_rect(10.0, 10.0, 80.0, 4.0, 0.0);
/// #         for x in doors {
/// #             page.fill_rect(*x, 14.0, 6.0, 20.0, 0.5);
/// #         }
/// #     });
/// #     Document::open(builder.finish())
/// # };
/// # let (old, new) = (plan(&[20.0])?, plan(&[60.0])?);
/// # let (old, new) = (old.page(0).ok_or("no page")?, new.page(0).ok_or("no page")?);
/// # let options = VisualOptions { objects: true, ..VisualOptions::default() };
/// # let objects = old.compare_visually(&new, &options).objects.ok_or("not asked for")?;
/// // Where a door is on the new plan, and which of what that draws it is.
/// let place: &VisualObjectPlace = objects.changes[0].new.as_ref().ok_or("it is gone")?;
/// assert_eq!(place.rect, (60.0, 14.0, 66.0, 34.0));
/// # let numbers = format!("{:?}", place.object);
/// # assert!(numbers.contains('1'), "{numbers}");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct VisualObjectPlace {
    /// The object it is, or is of, as [`crate::page_objects::read`] numbers those of the page.
    pub object: ObjectId,
    /// The box of what there is to see of it: the left side, the bottom, the right side and the
    /// top, in the page's default user space, `/Rotate` not applied. That of its glyphs, of its
    /// path with the width of its line, or of its image, as far as its clips and the sides of
    /// the page let it through.
    pub rect: (f64, f64, f64, f64),
}

/// What was found of two pages, with where it is on the pages as they are laid.
pub(super) struct Found {
    pub(super) objects: VisualObjects,
    /// For each of the changes where it is on the old page and on the new one.
    pub(super) places: Vec<[Option<Sides>; 2]>,
}

/// Some parts of one object that are told as one.
struct Piece {
    /// Which of its page's objects they are of, and which of its parts.
    thing: usize,
    parts: Vec<usize>,
    /// What there is to see of them.
    shows: Sides,
    /// The box of their points.
    sides: Sides,
}

/// Things looked up by what they are and by numbers that may be a little off.
struct Index {
    near: f64,
    lists: HashMap<(usize, Vec<i64>), Vec<usize>>,
    /// How many more points may be compared with what is in it.
    left: usize,
}

/// The two pages compared.
struct Pages<'c, 'o> {
    drawn: [&'c Drawn<'o>; 2],
    looks: Looks<'c, 'o>,
    /// How far two points may be from each other that are one.
    near: f64,
    /// How far two parts of an object may be from each other that are told as one.
    gap: f64,
    /// For each part of either page which of the other is the same.
    same: [Vec<Option<usize>>; 2],
}

impl Compared<'_> {
    /// What the two pages draw that is not the same on both.
    pub(super) fn objects(&self) -> Found {
        let Shift(shift) = self.shift;
        let shift = shift.map(|by| by as f64 / super::shift::PARTS as f64 / self.scale);
        let sheets = Sheets {
            scale: self.scale,
            shift: (shift[0], shift[1]),
            ignored: &self.ignored,
        };
        let [old, new] = self.pages;
        let mut kinds = HashMap::new();
        let read = [old, new].map(|page| drawn::read(page, &self.options.render));
        let [old_read, new_read] = &read;
        let old_drawn = Drawn::of(old, old_read, false, &sheets, &mut kinds, self.options);
        let new_drawn = Drawn::of(new, new_read, true, &sheets, &mut kinds, self.options);
        let drawn = [&old_drawn, &new_drawn];
        let off = if self.options.align > 0.0 { OFF } else { 0.0 };
        let near = NEAR + off / self.scale;
        let mut pages = Pages {
            drawn,
            looks: Looks::of([old, new], drawn, near, self.options.threshold),
            near,
            gap: self.gap(),
            same: drawn.map(|page| vec![None; page.parts.len()]),
        };
        let changes = pages.changes();

        let user_space = |page: &Page, (dx, dy): Point, sides: Sides| {
            let corner = |x: f64, y: f64| page.placed_from(1.0, (x + dx, y + dy));
            let (one, other) = (corner(sides.0, sides.1), corner(sides.2, sides.3));
            (
                one.0.min(other.0),
                one.1.min(other.1),
                one.0.max(other.0),
                one.1.max(other.1),
            )
        };
        let mut found = Found {
            objects: VisualObjects {
                changes: Vec::with_capacity(changes.len()),
                unread: read.iter().map(drawn::Read::unread).sum(),
            },
            places: Vec::with_capacity(changes.len()),
        };
        for (change, [of_old, of_new]) in changes {
            let kind = of_new.as_ref().and_then(|piece| new_drawn.kind(piece));
            let kind = kind.or_else(|| old_drawn.kind(of_old.as_ref()?));
            let Some(kind) = kind else {
                continue;
            };
            found.places.push([
                of_old.as_ref().map(|piece| piece.shows),
                of_new.as_ref().map(|piece| piece.shows),
            ]);
            let place = |page: &Page, drawn: &Drawn, by: Point, piece: Piece| VisualObjectPlace {
                object: drawn.id(&piece),
                rect: user_space(page, by, piece.shows),
            };
            found.objects.changes.push(VisualObject {
                kind,
                change,
                old: of_old.map(|piece| place(old, &old_drawn, (0.0, 0.0), piece)),
                new: of_new.map(|piece| place(new, &new_drawn, sheets.shift, piece)),
            });
        }
        found
    }
}

/// Something that is not the same: what became of it, and the piece that each page has of it.
type Change = (VisualObjectChange, [Option<Piece>; 2]);

impl Pages<'_, '_> {
    fn changes(&mut self) -> Vec<Change> {
        self.find_in_place(true);
        self.find_in_place(false);
        let mut changes = self.altered();
        let [old, new] = [0, 1].map(|side| self.pieces(side));
        self.moved(old, new, &mut changes);
        let shows = |change: &Change| {
            let [old, new] = &change.1;
            let piece = new.as_ref().or(old.as_ref());
            piece.map_or((0.0, 0.0), |piece| (piece.shows.1, piece.shows.0))
        };
        crate::sort::by(&mut changes, |a, b| {
            let (a, b) = (shows(a), shows(b));
            a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1))
        });
        changes
    }

    /// Finds for the parts of the old page those of the new that are the same at the same place,
    /// and where `alike` says so look alike too.
    fn find_in_place(&mut self, alike: bool) {
        let [old, new] = self.drawn;
        let mut index = Index::of(self.near);
        // The last is the first that is taken out of a list.
        for (at, part) in new.parts.iter().enumerate().rev() {
            if self.same[1].get(at).is_some_and(Option::is_none) {
                index.add(part.is, &part.numbers(), at);
            }
        }
        for (at, part) in old.parts.iter().enumerate() {
            if self.same[0].get(at).is_none_or(Option::is_some) {
                continue;
            }
            let points = old.points(part);
            let looks = &mut self.looks;
            let found = index.take(part.is, &part.numbers(), points.len(), |other| {
                let Some(other) = new.parts.get(other) else {
                    return false;
                };
                let is_there = are_near(points, new.points(other), self.near);
                is_there && (!alike || looks.are_alike([part, other]))
            });
            let [of_old, of_new] = &mut self.same;
            if let Some((of_old, found)) = of_old.get_mut(at).zip(found) {
                *of_old = Some(found);
                if let Some(of_new) = of_new.get_mut(found) {
                    *of_new = Some(at);
                }
            }
        }
    }

    /// What is in its place and does not look alike on the two pages.
    fn altered(&mut self) -> Vec<Change> {
        let [old, new] = self.drawn;
        let mut changes: Vec<Change> = Vec::new();
        for (at, part) in old.parts.iter().enumerate() {
            let other = self.same[0].get(at).copied().flatten();
            let Some((at_other, other)) = other.and_then(|at| Some((at, new.parts.get(at)?)))
            else {
                continue;
            };
            if self.looks.are_alike([part, other]) {
                continue;
            }
            let last = changes.last_mut().map(|(_, pieces)| pieces);
            if let Some([Some(of_old), Some(of_new)]) = last {
                let goes_on = of_old.thing == part.thing && of_new.thing == other.thing;
                if goes_on && are_by(of_old.shows, part.shows, self.gap) {
                    of_old.add(at, part);
                    of_new.add(at_other, other);
                    continue;
                }
            }
            changes.push((
                VisualObjectChange::Altered,
                [Some(Piece::of(at, part)), Some(Piece::of(at_other, other))],
            ));
        }
        changes
    }

    /// What of one of the pages is not in its place on the other, in pieces.
    fn pieces(&self, side: usize) -> Vec<Piece> {
        let (Some(drawn), Some(same)) = (self.drawn.get(side), self.same.get(side)) else {
            return Vec::new();
        };
        let mut pieces: Vec<Piece> = Vec::new();
        for thing in &drawn.things {
            let own = |at: usize| Some((at, drawn.parts.get(at)?));
            let parts = || thing.parts.clone().filter_map(own);
            let is_there = |at: usize| same.get(at).is_some_and(Option::is_some);
            let count = thing.parts.clone().filter(|at| is_there(*at)).count();
            if 2 * count < thing.parts.len() {
                pieces.extend(Piece::whole(parts()));
                continue;
            }
            let mut last: Option<Piece> = None;
            for (at, part) in parts().filter(|(at, _)| !is_there(*at)) {
                match &mut last {
                    Some(piece) if are_by(piece.shows, part.shows, self.gap) => piece.add(at, part),
                    _ => pieces.extend(last.replace(Piece::of(at, part))),
                }
            }
            pieces.extend(last);
        }
        pieces
    }

    /// Adds to `changes` what of the pieces of the two pages is one thing that was moved, and
    /// what only the one page has.
    fn moved(&mut self, old: Vec<Piece>, new: Vec<Piece>, changes: &mut Vec<Change>) {
        let shapes = self.shapes([&old, &new]);
        let pairs = pairs([&old, &new], &shapes, 2.0 * self.near);
        let mut new: Vec<Option<Piece>> = new.into_iter().map(Some).collect();
        for (piece, to) in old.into_iter().zip(pairs) {
            let Some(to) = to.and_then(|to| new.get_mut(to)?.take()) else {
                changes.push((VisualObjectChange::Removed, [Some(piece), None]));
                continue;
            };
            // What is where it was has not been moved, whatever its parts were found to be.
            if !are_near(&[piece.corner()], &[to.corner()], self.near) {
                changes.push((VisualObjectChange::Moved, [Some(piece), Some(to)]));
            }
        }
        let added = new.into_iter().flatten();
        changes.extend(added.map(|piece| (VisualObjectChange::Added, [None, Some(piece)])));
    }

    /// Which shape each piece of the two pages has. Two have one where they are of the same
    /// parts, which are at the same places in the one and in the other and are painted alike.
    fn shapes(&mut self, pieces: [&[Piece]; 2]) -> [Vec<usize>; 2] {
        /// The first piece that has a shape: which page it is on, which of that page's objects it
        /// is of, and its points.
        type First = (usize, usize, Vec<Point>);
        let mut first: Vec<First> = Vec::new();
        let mut index = Index::of(2.0 * self.near);
        let mut sequences: HashMap<Vec<usize>, usize> = HashMap::new();
        let mut shape = |side: usize, piece: &Piece| {
            let own = self.drawn.get(side)?;
            let parts = || piece.parts.iter().filter_map(|at| own.parts.get(*at));
            let next = sequences.len();
            let is = parts().map(|part| part.is).collect();
            let sequence = *sequences.entry(is).or_insert(next);
            let (x0, y0, x1, y1) = piece.sides;
            let points = parts().flat_map(|part| own.points(part));
            let points: Vec<Point> = points.map(|(x, y)| (x - x0, y - y0)).collect();
            let size = [x1 - x0, y1 - y0];
            let found = index.find(sequence, &size, points.len(), |shape| {
                first.get(shape).is_some_and(|(page, thing, others)| {
                    are_near(&points, others, 2.0 * self.near)
                        && self
                            .looks
                            .are_painted_alike((side, piece.thing), (*page, *thing))
                })
            });
            Some(found.unwrap_or_else(|| {
                index.add(sequence, &size, first.len());
                first.push((side, piece.thing, points));
                first.len() - 1
            }))
        };
        let [old, new] = pieces;
        [
            old.iter().filter_map(|piece| shape(0, piece)).collect(),
            new.iter().filter_map(|piece| shape(1, piece)).collect(),
        ]
    }
}

/// For each of the old pieces which of the new ones it is, where one is left of its shape: the
/// one that is as far on as most others are, and else the next in the order drawn. A place may be
/// off by `near`.
fn pairs([old, new]: [&[Piece]; 2], shapes: &[Vec<usize>; 2], near: f64) -> Vec<Option<usize>> {
    let [of_old, of_new] = shapes;
    let mut pairs = vec![None; old.len()];
    let mut is_free = vec![true; new.len()];
    let mut places = Index::of(near);
    let mut in_order: HashMap<usize, Vec<usize>> = HashMap::new();
    for (at, (piece, shape)) in new.iter().zip(of_new).enumerate().rev() {
        let (x, y) = piece.corner();
        places.add(*shape, &[x, y], at);
        in_order.entry(*shape).or_default().push(at);
    }
    for by in ways([old, new], shapes) {
        for ((piece, shape), pair) in old.iter().zip(of_old).zip(&mut pairs) {
            if pair.is_some() {
                continue;
            }
            let (x, y) = piece.corner();
            let to = (x + by.0, y + by.1);
            *pair = places.take(*shape, &[to.0, to.1], 1, |at| {
                let place = new.get(at).map(Piece::corner);
                place.is_some_and(|place| are_near(&[place], &[to], near))
            });
            if let Some(is_free) = pair.and_then(|at| is_free.get_mut(at)) {
                *is_free = false;
            }
        }
    }
    for (shape, pair) in of_old.iter().zip(&mut pairs) {
        while pair.is_none() {
            let Some(next) = in_order.get_mut(shape).and_then(Vec::pop) else {
                break;
            };
            *pair = is_free
                .get(next)
                .is_some_and(|is_free| *is_free)
                .then_some(next);
        }
    }
    pairs
}

/// How far on things were moved, the way that most were first, told by the shapes that only one
/// piece of either page has.
fn ways([old, new]: [&[Piece]; 2], shapes: &[Vec<usize>; 2]) -> Vec<Point> {
    /// Where the only piece is that has a shape; nowhere where several have it.
    type Alone = HashMap<usize, Option<Point>>;
    let alone = |pieces: &[Piece], shapes: &[usize]| {
        let mut alone = Alone::new();
        for (piece, shape) in pieces.iter().zip(shapes) {
            let corner = Some(piece.corner());
            alone
                .entry(*shape)
                .and_modify(|other| *other = None)
                .or_insert(corner);
        }
        alone
    };
    let [of_old, of_new] = shapes;
    let (from, to) = (alone(old, of_old), alone(new, of_new));
    let mut ways: Vec<(usize, Point)> = Vec::new();
    let mut known: HashMap<(i64, i64), usize> = HashMap::new();
    for shape in of_old {
        let ends = (from.get(shape).copied().flatten()).zip(to.get(shape).copied().flatten());
        let Some((from, to)) = ends else {
            continue;
        };
        let by = (to.0 - from.0, to.1 - from.1);
        let way = *known.entry((cell(by.0), cell(by.1))).or_insert(ways.len());
        match ways.get_mut(way) {
            Some((count, _)) => *count += 1,
            None => ways.push((1, by)),
        }
    }
    crate::sort::by(&mut ways, |(count, by), (other, other_by)| {
        let far = |by: &Point| by.0.abs() + by.1.abs();
        other.cmp(count).then(far(by).total_cmp(&far(other_by)))
    });
    ways.into_iter().map(|(_, by)| by).take(MOST_WAYS).collect()
}

impl Piece {
    fn of(at: usize, part: &Part) -> Piece {
        Piece {
            thing: part.thing,
            parts: vec![at],
            shows: part.shows,
            sides: part.sides,
        }
    }

    fn add(&mut self, at: usize, part: &Part) {
        self.parts.push(at);
        self.shows = around(self.shows, part.shows);
        self.sides = around(self.sides, part.sides);
    }

    /// Its upper left corner, that of its points.
    fn corner(&self) -> Point {
        (self.sides.0, self.sides.1)
    }

    /// One of all of `parts`, where there are some.
    fn whole<'p>(mut parts: impl Iterator<Item = (usize, &'p Part)>) -> Option<Piece> {
        let (at, part) = parts.next()?;
        let mut piece = Piece::of(at, part);
        for (at, part) in parts {
            piece.add(at, part);
        }
        Some(piece)
    }
}

impl Index {
    fn of(near: f64) -> Index {
        Index {
            near,
            lists: HashMap::new(),
            left: MOST_COMPARED,
        }
    }

    /// Adds `at`, which is `what` and has the numbers `numbers`.
    fn add(&mut self, what: usize, numbers: &[f64], at: usize) {
        let cells = numbers.iter().map(|number| cell(*number)).collect();
        self.lists.entry((what, cells)).or_default().push(at);
    }

    /// The lists of what is `what` and may have the numbers `numbers`.
    fn near(&self, what: usize, numbers: &[f64]) -> Vec<(usize, Vec<i64>)> {
        let mut keys = vec![(what, Vec::with_capacity(numbers.len()))];
        for number in numbers {
            let (from, to) = (cell(number - self.near), cell(number + self.near));
            let with = |(what, cells): (usize, Vec<i64>)| {
                (from..=to).map(move |cell| (what, [&cells[..], &[cell]].concat()))
            };
            keys = keys.into_iter().flat_map(with).collect();
        }
        keys
    }

    /// Which list, and which place in it, has the last that `is_it` of those that are `what` and
    /// may have the numbers `numbers`. Each that is looked at has `points` compared.
    fn place(
        &mut self,
        what: usize,
        numbers: &[f64],
        points: usize,
        mut is_it: impl FnMut(usize) -> bool,
    ) -> Option<((usize, Vec<i64>), usize)> {
        let each = points.saturating_add(EACH_COMPARED);
        for key in self.near(what, numbers) {
            let list = self.lists.get(&key).map(Vec::as_slice).unwrap_or_default();
            for (place, at) in list.iter().enumerate().rev() {
                self.left = self.left.checked_sub(each)?;
                if is_it(*at) {
                    return Some((key, place));
                }
            }
        }
        None
    }

    /// What is there.
    fn find(
        &mut self,
        what: usize,
        numbers: &[f64],
        points: usize,
        is_it: impl FnMut(usize) -> bool,
    ) -> Option<usize> {
        let (key, place) = self.place(what, numbers, points, is_it)?;
        self.lists.get(&key)?.get(place).copied()
    }

    /// What is there, which is in the index no more then.
    fn take(
        &mut self,
        what: usize,
        numbers: &[f64],
        points: usize,
        is_it: impl FnMut(usize) -> bool,
    ) -> Option<usize> {
        let (key, place) = self.place(what, numbers, points, is_it)?;
        let list = self.lists.get_mut(&key)?;
        (place < list.len()).then(|| list.remove(place))
    }
}

/// Which cell `number` is in; that of nought for what is no number.
fn cell(number: f64) -> i64 {
    // The cast holds what is further than any page is wide.
    (number / CELL).floor() as i64
}

/// Whether each of `points` is no further than `near` from the one of `others` in its place,
/// across and down, and there are as many.
fn are_near(points: &[Point], others: &[Point], near: f64) -> bool {
    let is_near = |(one, other): (&Point, &Point)| {
        (one.0 - other.0).abs() <= near && (one.1 - other.1).abs() <= near
    };
    points.len() == others.len() && points.iter().zip(others).all(is_near)
}

/// Whether two boxes are no further than `gap` from each other, across and down.
fn are_by(one: Sides, other: Sides, gap: f64) -> bool {
    one.0 - gap <= other.2
        && other.0 - gap <= one.2
        && one.1 - gap <= other.3
        && other.1 - gap <= one.3
}

/// The box round two.
fn around(one: Sides, other: Sides) -> Sides {
    (
        one.0.min(other.0),
        one.1.min(other.1),
        one.2.max(other.2),
        one.3.max(other.3),
    )
}

/// What two boxes have in common, a side or a corner among it.
fn both(one: Sides, other: Sides) -> Option<Sides> {
    let both = (
        one.0.max(other.0),
        one.1.max(other.1),
        one.2.min(other.2),
        one.3.min(other.3),
    );
    (both.0 <= both.2 && both.1 <= both.3).then_some(both)
}
