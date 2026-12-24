//! What there is to see of what a page draws, in parts.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use tinker_pdf_content::Matrix;

use super::{around, both, Piece, Point, Sides, VisualObjectKind};
use crate::page_objects::{
    marks_nothing, Leaf, Leaves, ObjectId, ObjectKind, PageObject, PageObjects, Reader,
};
use crate::resources::{Operation, PageResources};
use crate::vector::{self, PathSegment};
use crate::{Page, RenderOptions, VisualOptions};

/// A page's objects as they were read, with what the names in its content stand for.
pub(super) struct Read {
    objects: PageObjects,
    names: Arc<PageResources>,
}

/// Reads what `page` draws of its own content, with the layers that a render of `options` shows.
pub(super) fn read(page: &Page, options: &RenderOptions) -> Read {
    let operation = Operation::rendering(None, options.usage)
        .at_magnification(options.magnification)
        .with_layers(options.layers.clone())
        .reporting_no_glyphs();
    let names = Arc::new(PageResources::new_in(
        &page.doc,
        &page.inner,
        None,
        operation,
    ));
    let objects = Reader::of_document(&page.doc).uncropped(&page.inner, &names);
    Read { objects, names }
}

impl Read {
    /// How many objects the page draws that were not read.
    pub(super) fn unread(&self) -> usize {
        self.objects.drawn().saturating_sub(self.objects.kept())
    }
}

/// How the two pages lie on each other.
pub(super) struct Sheets<'s> {
    /// How many pixels of the pictures a point is.
    pub(super) scale: f64,
    /// How much further to the right and down what is on the new page is, in points.
    pub(super) shift: Point,
    /// What is left out, in pixels of the old page's picture.
    pub(super) ignored: &'s [[i64; 4]],
}

impl Sheets<'_> {
    /// Whether nothing of `shows` is outside a rectangle that is left out.
    fn is_ignored(&self, shows: Sides) -> bool {
        let (left, top, right, bottom) = shows;
        // The casts hold what is past the sides of every page.
        let first = |at: f64| (at * self.scale).floor() as i64;
        let after = |at: f64| (at * self.scale).ceil() as i64;
        let pixels = [first(left), first(top), after(right), after(bottom)];
        let is_round = |rectangle: &[i64; 4]| {
            rectangle[0] <= pixels[0]
                && rectangle[1] <= pixels[1]
                && pixels[2] <= rectangle[2]
                && pixels[3] <= rectangle[3]
        };
        self.ignored.iter().any(is_round)
    }
}

/// Something that shows and can be told from what is beside it.
pub(super) struct Part {
    /// What it is, by the number that [`Drawn::of`] gave that.
    pub(super) is: usize,
    points: Range<usize>,
    /// Which object it is of, and which glyph or subpath of it.
    pub(super) thing: usize,
    at: usize,
    /// The box of its points.
    pub(super) sides: Sides,
    /// What there is to see of it: that with the width of its line, as far as its clips and the
    /// sides of the page let it through.
    pub(super) shows: Sides,
}

impl Part {
    /// What it is looked up by, beside what it is.
    pub(super) fn numbers(&self) -> [f64; 4] {
        let (x0, y0, x1, y1) = self.sides;
        [x0, y0, x1, y1]
    }
}

/// An object of which there is something to see.
pub(super) struct Thing {
    leaf: usize,
    /// Which parts are its own.
    pub(super) parts: Range<usize>,
}

/// What there is to see of what a page draws.
pub(super) struct Drawn<'o> {
    leaves: Leaves<'o>,
    /// The page: where it lies.
    pub(super) sheet: Sides,
    /// From the page's default user space to where that is on the old page as it is shown.
    view: Matrix,
    pub(super) things: Vec<Thing>,
    pub(super) parts: Vec<Part>,
    points: Vec<Point>,
}

/// The numbers of what parts are: the text of a glyph, the operators of a subpath.
pub(super) type Kinds = HashMap<Vec<u8>, usize>;

impl<'o> Drawn<'o> {
    /// What `page` draws, `read` of it: the new one where `is_new` says so.
    pub(super) fn of(
        page: &Page,
        read: &'o Read,
        is_new: bool,
        sheets: &Sheets,
        kinds: &mut Kinds,
        options: &VisualOptions,
    ) -> Drawn<'o> {
        let (dx, dy) = if is_new { sheets.shift } else { (0.0, 0.0) };
        let (width, height) = page.size();
        let mut drawn = Drawn {
            leaves: read.objects.leaves(Arc::clone(&read.names)),
            sheet: (-dx, -dy, width - dx, height - dy),
            view: page.base_at(1.0).then(&Matrix::translate(-dx, -dy)),
            things: Vec::new(),
            parts: Vec::new(),
            points: Vec::new(),
        };
        if !options.render.content {
            return drawn;
        }
        for leaf in 0..drawn.leaves.leaves.len() {
            let first = drawn.parts.len();
            drawn.add(leaf, &read.objects, sheets, kinds, &options.render);
            let parts = first..drawn.parts.len();
            if !parts.is_empty() {
                drawn.things.push(Thing { leaf, parts });
            }
        }
        drawn
    }

    /// The object that `thing` is.
    pub(super) fn leaf(&self, thing: usize) -> Option<&Leaf<'o>> {
        self.leaves.leaves.get(self.things.get(thing)?.leaf)
    }

    pub(super) fn leaves(&self) -> &Leaves<'o> {
        &self.leaves
    }

    pub(super) fn points(&self, part: &Part) -> &[Point] {
        self.points.get(part.points.clone()).unwrap_or_default()
    }

    /// How much longer a length of the space that `object` is drawn in is on the page as it is
    /// shown.
    pub(super) fn expansion(&self, object: &PageObject) -> f64 {
        matrix(&object.placement).then(&self.view).expansion()
    }

    /// Which of the page's objects `piece` is, or is of.
    pub(super) fn id(&self, piece: &Piece) -> ObjectId {
        let leaf = self.leaf(piece.thing);
        leaf.map_or_else(|| ObjectId::from(0), |leaf| leaf.id.clone())
    }

    /// What `piece` is.
    pub(super) fn kind(&self, piece: &Piece) -> Option<VisualObjectKind> {
        Some(match &self.leaf(piece.thing)?.object.kind {
            ObjectKind::Path { .. } => VisualObjectKind::Path,
            ObjectKind::Text(run) => {
                let glyph = |at: Option<&usize>| Some(self.parts.get(*at?)?.at);
                let (first, last) = (piece.parts.first(), piece.parts.last());
                let glyphs = glyph(first)?..=glyph(last)?;
                let glyphs = run.glyphs.get(glyphs).unwrap_or_default();
                VisualObjectKind::Text(glyphs.iter().map(|glyph| &*glyph.text).collect())
            }
            ObjectKind::Shading { .. } => VisualObjectKind::Shading,
            _ => VisualObjectKind::Image,
        })
    }

    /// Adds the parts that show of the leaf `at`.
    fn add(
        &mut self,
        at: usize,
        page: &PageObjects,
        sheets: &Sheets,
        kinds: &mut Kinds,
        options: &RenderOptions,
    ) {
        let Some(leaf) = self.leaves.leaves.get(at) else {
            return;
        };
        let (object, stream) = (leaf.object, leaf.stream);
        if object.hidden_by.is_some() {
            return;
        }
        let clip = object.clip.filter(|_| !options.cull.clips);
        let clip = clip.map(|clip| page.clips().get(clip).and_then(|clip| clip.visible));
        let within = match clip {
            // Its clips let nothing through.
            Some(None) => return,
            Some(Some(clip)) => both(self.placed(clip), self.sheet),
            None => Some(self.sheet),
        };
        let Some(within) = within else {
            return;
        };
        let mut adding = Adding {
            drawn: self,
            kinds,
            sheets,
            within,
            grown: 0.0,
        };
        let cull = &options.cull;
        match &object.kind {
            ObjectKind::Path {
                segments,
                fill,
                stroke,
                ..
            } if !cull.paths => {
                let is_filled = fill.is_some() && object.fill.alpha > 0.0;
                let is_stroked = *stroke && object.stroke.alpha > 0.0;
                if is_stroked {
                    let width = vector::page_width(&object.line, &object.placement);
                    let expansion = adding.drawn.view.expansion();
                    adding.grown = width.unwrap_or(0.0) * expansion / 2.0;
                }
                if is_filled || is_stroked {
                    adding.path(segments);
                }
            }
            ObjectKind::Text(run) if !cull.text => {
                let is_filled = run.render_mode.fills() && object.fill.alpha > 0.0;
                let is_stroked = run.render_mode.strokes() && object.stroke.alpha > 0.0;
                for (at, glyph) in run.glyphs.iter().enumerate() {
                    let is_blank = !glyph.text.is_empty() && glyph.text.chars().all(marks_nothing);
                    if is_blank || !(is_filled || is_stroked) {
                        continue;
                    }
                    let is = match &*glyph.text {
                        "" => [&b"c"[..], &glyph.code.to_be_bytes()].concat(),
                        text => [&b"t"[..], text.as_bytes()].concat(),
                    };
                    let quad = &glyph.quad;
                    adding.part(is, &[quad.ul, quad.ur, quad.lr, quad.ll], at);
                }
            }
            ObjectKind::Image { name, .. } if !cull.images && object.fill.alpha > 0.0 => {
                let stream = adding.drawn.leaves.streams.get(stream);
                if stream.is_some_and(|stream| stream.names.xobject(name).is_some()) {
                    adding.part(b"i".to_vec(), &square(object), 0);
                }
            }
            ObjectKind::InlineImage if !cull.images && object.fill.alpha > 0.0 => {
                adding.part(b"i".to_vec(), &square(object), 0);
            }
            ObjectKind::Shading { .. } if !cull.shadings && object.fill.alpha > 0.0 => {
                // It paints all that its clip lets through, from the origin of the space it is
                // painted in.
                let mut points = vec![matrix(&object.placement).apply(0.0, 0.0)];
                if let Some(Some((x0, y0, x1, y1))) = clip {
                    points.extend([(x0, y0), (x1, y1)]);
                }
                adding.part(b"s".to_vec(), &points, 0);
                if let Some(part) = adding.drawn.parts.last_mut() {
                    part.shows = within;
                }
            }
            _ => {}
        }
    }

    /// The box that `sides`, of the page's default user space, is where the page lies.
    fn placed(&self, (x0, y0, x1, y1): Sides) -> Sides {
        let (one, other) = (self.view.apply(x0, y0), self.view.apply(x1, y1));
        around(
            (one.0, one.1, one.0, one.1),
            (other.0, other.1, other.0, other.1),
        )
    }
}

/// What adds the parts of an object.
struct Adding<'a, 'o> {
    drawn: &'a mut Drawn<'o>,
    kinds: &'a mut Kinds,
    sheets: &'a Sheets<'a>,
    /// What its clips and the sides of the page let through.
    within: Sides,
    /// How far what there is to see of it goes past its points.
    grown: f64,
}

impl Adding<'_, '_> {
    /// Adds the part `at`, which is `is` and has `points` in the page's default user space, where
    /// there is something to see of it that is not left out.
    fn part(&mut self, is: Vec<u8>, points: &[Point], at: usize) {
        let view = self.drawn.view;
        let points = points.iter().map(|(x, y)| view.apply(*x, *y));
        let first = self.drawn.points.len();
        self.drawn.points.extend(points);
        let own = first..self.drawn.points.len();
        let points = self.drawn.points.get(own.clone()).unwrap_or_default();
        let is_finite = points.iter().all(|(x, y)| x.is_finite() && y.is_finite());
        let sides = points.iter().map(|(x, y)| (*x, *y, *x, *y)).reduce(around);
        let shows = sides.filter(|_| is_finite).and_then(|(x0, y0, x1, y1)| {
            let by = self.grown;
            both((x0 - by, y0 - by, x1 + by, y1 + by), self.within)
        });
        let shows = shows.filter(|shows| !self.sheets.is_ignored(*shows));
        let Some((sides, shows)) = sides.zip(shows) else {
            self.drawn.points.truncate(first);
            return;
        };
        let next = self.kinds.len();
        self.drawn.parts.push(Part {
            is: *self.kinds.entry(is).or_insert(next),
            points: own,
            thing: self.drawn.things.len(),
            at,
            sides,
            shows,
        });
    }

    /// Adds the subpaths of a path.
    fn path(&mut self, segments: &[PathSegment]) {
        let mut subpaths = 0;
        let (mut is, mut points) = (vec![b'p'], Vec::new());
        for segment in segments {
            let operator = match *segment {
                PathSegment::MoveTo { x, y } => {
                    self.subpath(&mut subpaths, &mut is, &mut points);
                    points.push((x, y));
                    b'm'
                }
                PathSegment::LineTo { x, y } => {
                    points.push((x, y));
                    b'l'
                }
                PathSegment::CurveTo {
                    x1,
                    y1,
                    x2,
                    y2,
                    x3,
                    y3,
                } => {
                    points.extend([(x1, y1), (x2, y2), (x3, y3)]);
                    b'c'
                }
                PathSegment::Close => b'h',
            };
            is.push(operator);
        }
        self.subpath(&mut subpaths, &mut is, &mut points);
    }

    /// Adds a subpath, where it goes on from where it begins, and begins another.
    fn subpath(&mut self, subpaths: &mut usize, is: &mut Vec<u8>, points: &mut Vec<Point>) {
        let own = std::mem::replace(is, vec![b'p']);
        if own.len() > 2 {
            self.part(own, points, *subpaths);
        }
        *subpaths += 1;
        points.clear();
    }
}

fn matrix(m: &[f64; 6]) -> Matrix {
    let [a, b, c, d, e, f] = *m;
    Matrix { a, b, c, d, e, f }
}

/// The corners of the unit square that an image is drawn into (8.9.5).
fn square(object: &PageObject) -> [Point; 4] {
    let placement = matrix(&object.placement);
    [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)].map(|(x, y)| placement.apply(x, y))
}
