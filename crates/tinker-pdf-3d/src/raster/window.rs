//! A window of a picture as it is drawn, some pixels wide and high at a time.
//!
//! Every sample keeps the opaque face that is nearest it. Then the lines are laid
//! where none of those hides them, and at last what can be seen through, which is
//! kept by pixel, with all that lies one behind another. The colours are worked
//! out when it is known what shows them.
//!
//! What a sample shows it keeps as a number and no more, and the triangle or the
//! line that is meant is worked out again when it is looked at. So a window takes
//! as much room as it has pixels, however much is laid on them, and only what is
//! seen through takes any beside that. A pixel is the same in whatever window it
//! is drawn.

use std::cmp::Ordering;

use super::cover::{place, Edges, Extent, Spot, ACROSS, FIRST, NEXT, PARTS, SAMPLES};
use super::item::{Cutting, Item, Piece};
use super::marks::Mark;
use super::stroke::Stroke;
use super::{sixteen, Contents};
use crate::facet::Place;
use crate::surface::{Look, Surface};

/// How many pixels wide and high what is drawn at once is, at the most.
pub(super) const TILE: i32 = 128;
/// How many faces there is room for that are seen through, each once for every
/// pixel it is in: in what is drawn at once, and in one pixel.
pub(super) const LAYERS: usize = 1 << 18;
const DEEP: u16 = 2048;
// So there is room for a pixel by itself: for its own, and for those in the
// pixels round the place of a line, for each of its samples.
const _: () = assert!((1 + 4 * SAMPLES) * DEEP as usize <= LAYERS);

/// What a sample shows: a triangle of a face, or a line. It says which item that
/// is of, which of the item's faces or marks it is, and which of the triangles a
/// face comes down to. What is drawn before another is less.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct What(u64);

impl What {
    const NOTHING: What = What(u64::MAX);
    /// How many bits there are for a triangle's place among those of its face,
    /// and for a face's or a mark's among its item's.
    const PIECE: u32 = 15;
    const ELEMENT: u32 = 28;

    /// Whether there is a number for each of so many items, each with no more
    /// than so many faces or marks, and those of no more than so many triangles.
    pub(super) fn numbers(items: usize, elements: usize, pieces: usize) -> bool {
        let bits = [
            (items, 20),
            (elements, What::ELEMENT),
            (pieces, What::PIECE),
        ];
        bits.iter().all(|(count, bits)| *count < 1 << bits)
    }

    fn new(item: usize, element: usize, piece: usize) -> What {
        let [item, element, piece] = [item, element, piece].map(|part| part as u64);
        What((item << What::ELEMENT | element) << What::PIECE | piece)
    }

    fn item(self) -> usize {
        (self.0 >> (What::ELEMENT + What::PIECE)) as usize
    }

    fn element(self) -> usize {
        (self.0 >> What::PIECE & ((1 << What::ELEMENT) - 1)) as usize
    }

    fn piece(self) -> usize {
        (self.0 & ((1 << What::PIECE) - 1)) as usize
    }
}

/// Makes a list so long and each of its things the same.
fn refill<T: Clone>(list: &mut Vec<T>, count: usize, one: T) {
    list.clear();
    list.resize(count, one);
}

fn ends(ends: [i32; 2]) -> [i64; 2] {
    ends.map(i64::from)
}

/// What each sample of some pixels shows, and how near that is.
#[derive(Default)]
struct Samples {
    near: Vec<f64>,
    what: Vec<What>,
}

impl Samples {
    /// So many pixels that show nothing.
    fn clear(&mut self, pixels: usize) {
        refill(&mut self.near, pixels * SAMPLES, f64::NEG_INFINITY);
        refill(&mut self.what, pixels * SAMPLES, What::NOTHING);
    }

    /// Whether a sample shows what lies behind something so near: farther than
    /// that, or as far and drawn after it.
    fn yields(&self, at: usize, near: f64, what: What) -> bool {
        match (self.near.get(at), self.what.get(at)) {
            (Some(own), Some(shown)) => near > *own || near == *own && what < *shown,
            _ => false,
        }
    }

    fn put(&mut self, at: usize, near: f64, what: What) {
        if let (Some(own), Some(shown)) = (self.near.get_mut(at), self.what.get_mut(at)) {
            (*own, *shown) = (near, what);
        }
    }

    /// What the samples of a pixel show.
    fn of(&self, pixel: Option<usize>) -> [What; SAMPLES] {
        let own = pixel.and_then(|pixel| self.what.get(pixel * SAMPLES..)?.first_chunk());
        own.copied().unwrap_or([What::NOTHING; SAMPLES])
    }
}

/// A face that is seen through, in one pixel.
struct Layer {
    what: What,
    /// [`Edges::plane`].
    plane: [f64; 3],
    look: Look,
    /// Where the one that was laid before it in the pixel is, counted from one,
    /// or nought.
    next: u32,
    /// The samples it has there, a bit for each.
    mask: u16,
}

impl Layer {
    fn has(&self, sample: usize) -> bool {
        self.mask >> sample & 1 == 1
    }

    /// How near its plane is, so many samples to the right of the pixel's first
    /// and so many down.
    fn near(&self, [right, below]: [f64; 2]) -> f64 {
        let [near, across, down] = self.plane;
        near + right * across + below * down
    }

    /// Whether it lies before a place of a line, as in [`Window::hides`]: at a
    /// sample beside that, and at the place, which is so many samples to the right
    /// and down.
    fn before(&self, sample: usize, place: [f64; 2], limit: f64) -> bool {
        // Of a pixel, which is four samples wide, a sixty-fourth.
        let [_, across, down] = self.plane;
        let rounded = (across.abs() + down.abs()) * ACROSS as f64 / 64.0;
        self.near(steps(sample)) > limit && self.near(place) - rounded > limit
    }
}

fn steps(sample: usize) -> [f64; 2] {
    place(sample).map(|step| step as f64)
}

/// The faces that are seen through, by the pixels they are in.
#[derive(Default)]
struct Layers {
    all: Vec<Layer>,
    stacks: Vec<Stack>,
}

/// Those of one pixel.
#[derive(Clone, Copy, Default)]
struct Stack {
    /// Whether they are asked for.
    wanted: bool,
    /// Where the last of them is, counted from one, or nought.
    last: u32,
    /// How many there are, with those there was no room for among all.
    count: u16,
    /// How many there were when all that a window asks for was laid.
    counted: u16,
}

impl Layers {
    /// Those of a pixel, from the last to the first.
    fn of(&self, pixel: Option<usize>) -> impl Iterator<Item = &Layer> {
        let at = |place: u32| self.all.get((place as usize).checked_sub(1)?);
        let stack = pixel.and_then(|pixel| self.stacks.get(pixel));
        let last = stack.and_then(|stack| at(stack.last));
        std::iter::successors(last, move |layer| at(layer.next))
    }

    /// Those of a pixel, if they are asked for.
    fn wanted(&mut self, pixel: Option<usize>) -> Option<&mut Stack> {
        let stack = self.stacks.get_mut(pixel?)?;
        stack.wanted.then_some(stack)
    }

    /// Asks for those of a pixel.
    fn want(&mut self, pixel: Option<usize>) {
        if let Some(stack) = pixel.and_then(|pixel| self.stacks.get_mut(pixel)) {
            stack.wanted = true;
        }
    }

    /// Takes away all there are, and what is asked for.
    fn clear(&mut self) {
        self.all.clear();
        for stack in &mut self.stacks {
            *stack = Stack {
                counted: stack.counted,
                ..Stack::default()
            };
        }
    }

    /// Notes how many there are.
    fn count(&mut self) {
        for stack in &mut self.stacks {
            stack.counted = stack.count;
        }
    }

    /// Whether there is room for as many as there were in the pixels that are
    /// asked for.
    fn fit(&self) -> bool {
        let wanted = self.stacks.iter().filter(|stack| stack.wanted);
        wanted
            .map(|stack| usize::from(stack.counted))
            .sum::<usize>()
            <= LAYERS
    }
}

/// Where the pixels go, row by row from the first.
struct Out<'o> {
    from: [i64; 2],
    wide: usize,
    pixels: &'o mut [[u16; 3]],
}

impl Out<'_> {
    fn put(&mut self, [column, row]: [i64; 2], colour: [u16; 3]) {
        let [across, down] = [column - self.from[0], row - self.from[1]];
        let at = down as usize * self.wide + across as usize;
        if let Some(pixel) = self.pixels.get_mut(at) {
            *pixel = colour;
        }
    }
}

impl Contents {
    /// Draws some of the picture's pixels into `out`, which begins with the one at
    /// `from` and has rows of so many, and says whether any of them lacks
    /// something there was no room for.
    pub(super) fn draw(
        &self,
        own: Extent,
        from: [i64; 2],
        wide: usize,
        pixels: &mut [[u16; 3]],
    ) -> bool {
        let mut window = Window::new(self);
        let mut out = Out { from, wide, pixels };
        let tiles = |[first, last]: [i32; 2]| (first..last).step_by(TILE as usize);
        for row in tiles(own.rows) {
            for column in tiles(own.columns) {
                let tile = Extent {
                    columns: [column, column + TILE],
                    rows: [row, row + TILE],
                };
                window.draw(tile.within(&own), &mut out);
            }
        }
        window.crowded
    }

    /// What a triangle looks like, where there is so much of each of its corners
    /// on the picture, up to a factor.
    fn look(&self, shown: &Shown<'_>, shares: [f64; 3]) -> Option<Look> {
        // How much there is of the face's corners in the world, where a nearer
        // one has more. Past where its plane runs out of sight there is none.
        let within = |mut shares: [f64; 3]| {
            if self.stage.perspective {
                for (share, spot) in shares.iter_mut().zip(&shown.piece.triangle.spots) {
                    *share *= spot.near;
                }
            }
            let all = shares[0] + shares[1] + shares[2];
            let shares = shares.map(|share| share / all);
            (all > 0.0).then(|| shown.piece.shares.of(&shares))
        };
        let place = Place {
            here: within(shares)?,
            beside: shown.edges.beside(&shares).map(within),
        };
        Some(self.looked_at(shown.item, shown.surface, shown.face, &place))
    }

    /// What a line looks like at one of its places.
    fn stroked(
        &self,
        item: &Item,
        ink: &Surface,
        mark: &Mark,
        stroke: &Stroke,
        place: u32,
    ) -> Option<Look> {
        let share = stroke.share(place);
        // The next pixel is one further along it. A dot goes nowhere.
        let long = stroke.line.length();
        let pixel = if long > 0.0 { PARTS as f64 / long } else { 0.0 };
        let [here, beside] = [share, share + pixel].map(|share| {
            let [from, to] = stroke.line.ends.map(|end| end.near);
            // What there is of each end in the world: a nearer one has more.
            let share = if self.stage.perspective {
                let all = (1.0 - share) * from + share * to;
                (all > 0.0).then_some(share * to / all)?
            } else {
                share
            };
            let [from, to] = stroke.along;
            let share = from + (to - from) * share;
            let mut shares = [0.0; 3];
            *shares.get_mut(usize::from(mark.ends[0]))? += 1.0 - share;
            *shares.get_mut(usize::from(mark.ends[1]))? += share;
            Some(shares)
        });
        let place = Place {
            here: here?,
            beside: [beside; 2],
        };
        Some(self.looked_at(item, ink, mark.element as usize, &place))
    }

    /// What a face, a line or a point of an item looks like at a place on it.
    fn looked_at(&self, item: &Item, surface: &Surface, element: usize, place: &Place) -> Look {
        match surface {
            Surface::Flat { look, .. } => *look,
            Surface::Coated(coated) => {
                let facet = item.facet(element, &self.setting.eye);
                self.paints.look(coated, &facet, place, &self.setting)
            }
        }
    }
}

/// One of the triangles of a face, as it is laid or looked at.
struct Shown<'p> {
    item: &'p Item,
    surface: &'p Surface,
    face: usize,
    piece: Piece,
    edges: Edges,
}

impl Shown<'_> {
    /// How near its plane is at a place, or less by what the rounding of its
    /// corners may have done to that.
    fn carried_to(&self, spot: &Spot) -> f64 {
        self.edges.at(spot.at) - self.edges.slope() / 64.0
    }
}

/// The last thing that was worked out again: what lies side by side shows one
/// thing more often than not.
struct Lately<'p> {
    of: &'p Contents,
    cutting: Cutting,
    shown: Option<(What, Shown<'p>)>,
    stroke: Option<(What, Stroke)>,
}

impl<'p> Lately<'p> {
    fn face(&mut self, what: What) -> Option<&Shown<'p>> {
        let known = self.shown.as_ref().is_some_and(|(own, _)| *own == what);
        if !known {
            let shown = self.find(what);
            self.shown = shown.map(|shown| (what, shown));
        }
        self.shown.as_ref().map(|(_, shown)| shown)
    }

    fn find(&mut self, what: What) -> Option<Shown<'p>> {
        let (item, face) = (self.of.items.get(what.item())?, what.element());
        let surface = item.surface(face)?;
        let piece = item.piece(&self.of.stage, face, what.piece(), &mut self.cutting)?;
        Some(Shown {
            item,
            surface,
            face,
            piece,
            edges: piece.triangle.edges(),
        })
    }

    fn line(&mut self, what: What) -> Option<(&'p Item, &'p Mark, Stroke)> {
        let item = self.of.items.get(what.item())?;
        let mark = item.marks.get(what.element())?;
        let known = self.stroke.filter(|(own, _)| *own == what);
        let stroke = match known {
            Some((_, stroke)) => stroke,
            None => item.stroke(&self.of.stage, mark)?,
        };
        self.stroke = Some((what, stroke));
        Some((item, mark, stroke))
    }

    /// The colour of an opaque face in a pixel, which is what it has in the middle
    /// of its samples there; or of what is behind all of them.
    fn colour(&mut self, what: What, [column, row]: [i64; 2]) -> [f64; 3] {
        let of = self.of;
        let look = self.face(what).and_then(|shown| {
            let covered = shown.edges.covered(column, row);
            of.look(shown, shown.edges.middle(&covered))
        });
        look.map_or(of.ground, |look| look.over(&of.ground))
    }
}

/// A sample that shows a line, and the one of the line's places that speaks for
/// it.
#[derive(Clone, Copy)]
struct Told {
    what: What,
    place: u32,
    sample: u32,
}

impl Told {
    fn place(&self) -> (What, u32) {
        (self.what, self.place)
    }
}

struct Window<'p> {
    of: &'p Contents,
    lately: Lately<'p>,
    /// The pixels that are drawn, and those that faces are laid on: the same, and
    /// as many round them as the middle of a line in them may be away.
    own: Extent,
    round: Extent,
    /// The opaque faces, and those that are seen through.
    faces: Samples,
    layers: Layers,
    /// The lines, in the window's own pixels; for each sample the place that
    /// speaks for it, and at last its colour.
    lines: Samples,
    places: Vec<u32>,
    colours: Vec<[f64; 3]>,
    told: Vec<Told>,
    /// Whether each place of the line that is being laid is hidden, where that has
    /// been asked.
    asked: Vec<Option<bool>>,
    /// Whether a pixel lacks something that there was no room for.
    crowded: bool,
}

/// The samples round a place: the corners of the square between four of them that
/// it is in, each by its pixel and by which of the pixel's it is.
fn round(spot: &Spot) -> [([i64; 2], usize); 4] {
    let first = spot
        .at
        .map(|part| (i64::from(part) - FIRST).div_euclid(NEXT));
    [[0, 0], [1, 0], [0, 1], [1, 1]].map(|step: [i64; 2]| {
        let at = [first[0] + step[0], first[1] + step[1]];
        let [right, below] = at.map(|at| at.rem_euclid(ACROSS as i64) as usize);
        let pixel = at.map(|at| at.div_euclid(ACROSS as i64));
        (pixel, below * ACROSS + right)
    })
}

impl<'p> Window<'p> {
    fn new(of: &'p Contents) -> Window<'p> {
        Window {
            of,
            lately: Lately {
                of,
                cutting: Cutting::default(),
                shown: None,
                stroke: None,
            },
            own: Extent::default(),
            round: Extent::default(),
            faces: Samples::default(),
            layers: Layers::default(),
            lines: Samples::default(),
            places: Vec::new(),
            colours: Vec::new(),
            told: Vec::new(),
            asked: Vec::new(),
            crowded: false,
        }
    }

    /// Draws pixels into where they belong, no more than a [`TILE`] of them.
    fn draw(&mut self, own: Extent, out: &mut Out<'_>) {
        let of = self.of;
        (self.own, self.round) = (own, own.grown(of.margin));
        let pixels = self.round.pixels() as usize;
        self.faces.clear(pixels);
        refill(&mut self.layers.stacks, pixels, Stack::default());
        self.lay(&of.opaque, self.round, |window, what, shown, pixels| {
            window.lay_face(what, shown, pixels);
        });

        let samples = if of.lines.is_empty() {
            0
        } else {
            own.pixels() as usize
        };
        self.lines.clear(samples);
        refill(&mut self.places, samples * SAMPLES, 0);
        refill(&mut self.colours, samples * SAMPLES, [0.0; 3]);
        for (which, mark) in of.lines.within(own) {
            self.lay_line(What::new(which, mark, 0));
        }
        self.finish(own, false, out);
    }

    /// Goes over the triangles of some faces that have something in some pixels.
    fn lay(
        &mut self,
        runs: &super::Runs,
        pixels: Extent,
        mut each: impl FnMut(&mut Window<'p>, What, &Shown<'p>, &Extent),
    ) {
        let of = self.of;
        let mut cutting = Cutting::default();
        for (which, face) in runs.within(pixels) {
            let Some(item) = of.items.get(which) else {
                continue;
            };
            let Some(surface) = item.surface(face) else {
                continue;
            };
            item.pieces(&of.stage, face, &pixels, &mut cutting, |at, piece| {
                let shown = Shown {
                    item,
                    surface,
                    face,
                    piece: *piece,
                    edges: piece.triangle.edges(),
                };
                let own = piece.triangle.extent().within(&pixels);
                each(self, What::new(which, face, at), &shown, &own);
            });
        }
    }

    /// Lays down an opaque triangle: every sample it is nearest at shows it from
    /// now on.
    fn lay_face(&mut self, what: What, Shown { edges, .. }: &Shown<'_>, pixels: &Extent) {
        let [first, last] = ends(pixels.rows);
        for row in first..last {
            let [from, to] = edges.span(row, ends(pixels.columns));
            for column in from..to {
                let Some(pixel) = self.round.place(column, row) else {
                    continue;
                };
                let covered = edges.covered(column, row);
                for sample in (0..SAMPLES).filter(|sample| covered.mask >> sample & 1 == 1) {
                    let near = edges.near(&covered, sample);
                    let at = pixel * SAMPLES + sample;
                    if self.faces.yields(at, near, what) {
                        self.faces.put(at, near, what);
                    }
                }
            }
        }
    }

    /// Lays a line over the faces where none of them hides it: a sample shows the
    /// nearest line it is in, and of two at one distance the first drawn.
    fn lay_line(&mut self, what: What) {
        let Some((.., stroke)) = self.lately.line(what) else {
            return;
        };
        // Where there are no faces its middle may lie outside of the window, and
        // is hidden nowhere.
        let [begin, end] = stroke.places(&self.round).unwrap_or_default();
        refill(&mut self.asked, (end - begin) as usize, None);
        let line = &stroke.line;
        let extent = line.extent().within(&self.own);
        let [first, last] = ends(extent.rows);
        for row in first..last {
            let [from, to] = line.span(row, ends(extent.columns));
            for column in from..to {
                let Some(pixel) = self.own.place(column, row) else {
                    continue;
                };
                for sample in 0..SAMPLES {
                    let Some(share) = line.along(column, row, sample) else {
                        continue;
                    };
                    let place = stroke.nearest(share);
                    let spot = stroke.spot(place);
                    let at = pixel * SAMPLES + sample;
                    if !self.lines.yields(at, spot.near, what) {
                        continue;
                    }
                    let own = place.checked_sub(begin).map(|own| own as usize);
                    let known = own.and_then(|own| *self.asked.get(own)?);
                    let hidden = known.unwrap_or_else(|| self.hidden(&spot));
                    if let Some(known) = own.and_then(|own| self.asked.get_mut(own)) {
                        *known = Some(hidden);
                    }
                    if hidden {
                        continue;
                    }
                    self.lines.put(at, spot.near, what);
                    if let Some(own) = self.places.get_mut(at) {
                        *own = place;
                    }
                }
            }
        }
    }

    /// Whether what is opaque lies before a place of a line: before it at each of
    /// the samples round it. Of those round a place in a surface one at the least
    /// has the surface no nearer than it is there, whichever way that falls away,
    /// so a line in it is not hidden by it.
    fn hidden(&mut self, spot: &Spot) -> bool {
        let mut round = round(spot).into_iter();
        round.all(|(pixel, sample)| self.hides(pixel, sample, spot))
    }

    /// Whether the opaque face a sample shows lies before a place beside it: where
    /// the sample is, and at the place, as far as its plane is carried on.
    fn hides(&mut self, [column, row]: [i64; 2], sample: usize, spot: &Spot) -> bool {
        let Some(pixel) = self.round.place(column, row) else {
            return false;
        };
        let at = pixel * SAMPLES + sample;
        let (Some(near), Some(what)) = (self.faces.near.get(at), self.faces.what.get(at)) else {
            return false;
        };
        let limit = self.of.limit(spot);
        let shown = |lately: &mut Lately<'_>| {
            let shown = lately.face(*what);
            shown.is_some_and(|shown| shown.carried_to(spot) > limit)
        };
        *near > limit && shown(&mut self.lately)
    }

    /// Puts some of the window's pixels where they belong. Where more is seen
    /// through in them than there is room for they are done in halves, by how much
    /// that was in each pixel.
    fn finish(&mut self, own: Extent, counted: bool, out: &mut Out<'_>) {
        self.ask(&own);
        let alone = own.pixels() <= 1;
        let fits = alone || !counted || self.layers.fit();
        if fits && (self.lay_through(&own) || alone) {
            self.colour_lines();
            self.show(&own, out);
            return;
        }
        if !counted {
            self.layers.count();
        }
        for half in own.halves() {
            self.finish(half, true, out);
        }
    }

    /// Finds which places of lines some pixels show, and in which pixels it has to
    /// be known what is seen through: in the same, and in those that have a sample
    /// round one of the places.
    fn ask(&mut self, own: &Extent) {
        self.told.clear();
        self.layers.clear();
        let [columns, rows] = [own.columns, own.rows].map(ends);
        for row in rows[0]..rows[1] {
            for column in columns[0]..columns[1] {
                self.layers.want(self.round.place(column, row));
                let pixel = self.own.place(column, row);
                for (sample, what) in self.lines.of(pixel).into_iter().enumerate() {
                    let at = pixel.map_or(0, |pixel| pixel * SAMPLES + sample);
                    let place = self.places.get(at).filter(|_| what != What::NOTHING);
                    self.told.extend(place.map(|place| Told {
                        what,
                        place: *place,
                        sample: at as u32,
                    }));
                }
            }
        }
        self.told.sort_unstable_by_key(Told::place);
        if self.of.through.is_empty() {
            return;
        }
        for told in self
            .told
            .chunk_by(|one, other| one.place() == other.place())
        {
            let Some((.., stroke)) = self.lately.line(told[0].what) else {
                continue;
            };
            for ([column, row], _) in round(&stroke.spot(told[0].place)) {
                self.layers.want(self.round.place(column, row));
            }
        }
    }

    /// Lays what is seen through over the pixels it is asked for in, those of some
    /// and round them, and says whether there was room for all of it.
    fn lay_through(&mut self, own: &Extent) -> bool {
        let of = self.of;
        let mut fits = true;
        let pixels = own.grown(of.margin);
        self.lay(&of.through, pixels, |window, what, shown, pixels| {
            fits &= window.lay_over(what, shown, pixels);
        });
        fits
    }

    /// Lays a triangle that is seen through: every pixel has it as one more layer,
    /// with the samples at which nothing opaque is before it.
    ///
    /// Of what a pixel has no room for, all is left out that is laid last. That is
    /// the same in whatever window it is drawn, since all is laid in one order.
    fn lay_over(&mut self, what: What, shown: &Shown<'_>, pixels: &Extent) -> bool {
        let edges = &shown.edges;
        let mut fits = true;
        let [first, last] = ends(pixels.rows);
        for row in first..last {
            let [from, to] = edges.span(row, ends(pixels.columns));
            for column in from..to {
                let pixel = self.round.place(column, row);
                let room = self.layers.all.len();
                let Some(stack) = self.layers.wanted(pixel) else {
                    continue;
                };
                let covered = edges.covered(column, row);
                let seen = |sample: &usize| {
                    let near = edges.near(&covered, *sample);
                    let at = pixel.map_or(0, |pixel| pixel * SAMPLES + sample);
                    covered.mask >> sample & 1 == 1 && self.faces.yields(at, near, what)
                };
                let mask = (0..SAMPLES)
                    .filter(seen)
                    .fold(0, |mask, sample| mask | 1 << sample);
                if mask == 0 {
                    continue;
                }
                if stack.count == DEEP {
                    self.crowded = true;
                    continue;
                }
                stack.count += 1;
                if room == LAYERS {
                    fits = false;
                    continue;
                }
                let Some(look) = self.of.look(shown, edges.middle(&covered)) else {
                    continue;
                };
                let next = std::mem::replace(&mut stack.last, room as u32 + 1);
                self.layers.all.push(Layer {
                    what,
                    plane: edges.plane(&covered),
                    look,
                    next,
                    mask,
                });
            }
        }
        fits
    }

    /// Works out the colour of every place of a line that is shown, and gives it to
    /// the samples it speaks for.
    fn colour_lines(&mut self) {
        let told = std::mem::take(&mut self.told);
        for told in told.chunk_by(|one, other| one.place() == other.place()) {
            let colour = self.lined(told[0].what, told[0].place);
            for told in told {
                if let Some(own) = self.colours.get_mut(told.sample as usize) {
                    *own = colour.unwrap_or(self.of.ground);
                }
            }
        }
        self.told = told;
    }

    /// The colour of a line at one of its places among the faces: with those over
    /// it that lie before it and, where it is seen through itself, with those
    /// behind it too.
    ///
    /// They are the ones at one of the samples round the place: at the first of
    /// those where nothing opaque hides it that has the fewest of the others
    /// before it. So a line where a surface ends is as if it lay beside that, all
    /// along it.
    fn lined(&mut self, what: What, place: u32) -> Option<[f64; 3]> {
        let of = self.of;
        let (item, mark, stroke) = self.lately.line(what)?;
        let ink = item.ink(mark)?;
        let through = ink.seen_through();
        let look = of.stroked(item, ink, mark, &stroke, place)?;
        let spot = stroke.spot(place);
        let limit = of.limit(&spot);
        let mut best: Option<(usize, [i64; 2], usize)> = None;
        for (pixel, sample) in round(&spot) {
            if self.hides(pixel, sample, &spot) {
                continue;
            }
            let layers = self.layers.of(self.round.place(pixel[0], pixel[1]));
            let place = from_first(&spot, pixel);
            let before = layers.filter(|own| own.has(sample) && own.before(sample, place, limit));
            let count = before.count();
            if best.is_none_or(|(least, ..)| count < least) {
                best = Some((count, pixel, sample));
            }
        }
        let Some((_, pixel, sample)) = best else {
            return Some(look.over(&of.ground));
        };
        let at = self.round.place(pixel[0], pixel[1]);
        let place = from_first(&spot, pixel);
        let mut layers: Vec<(bool, f64, &Layer)> = Vec::new();
        for layer in self.layers.of(at).filter(|layer| layer.has(sample)) {
            let before = layer.before(sample, place, limit);
            if before || through {
                layers.push((before, layer.near(steps(sample)), layer));
            }
        }
        layers.sort_unstable_by(|one, other| {
            let side = one.0.cmp(&other.0);
            side.then_with(|| farther(&(one.1, one.2), &(other.1, other.2)))
        });
        let mut colour = of.ground;
        if through {
            colour = self.lately.colour(self.faces.of(at)[sample], pixel);
        }
        let behind = layers.partition_point(|(before, ..)| !before);
        let (behind, before) = layers.split_at(behind);
        let lay = |colour: [f64; 3], (.., layer): &(bool, f64, &Layer)| layer.look.over(&colour);
        colour = look.over(&behind.iter().fold(colour, lay));
        Some(before.iter().fold(colour, lay))
    }

    /// Puts what the samples of some pixels show where the pixels belong. One that
    /// shows nothing has its background there already.
    fn show(&mut self, own: &Extent, out: &mut Out<'_>) {
        let mut known: Vec<(What, [f64; 3])> = Vec::with_capacity(SAMPLES);
        let mut over: Vec<(f64, &Layer)> = Vec::new();
        let layers = &self.layers;
        let nothing = |list: &[What]| list.iter().all(|what| *what == What::NOTHING);
        let [columns, rows] = [own.columns, own.rows].map(ends);
        for row in rows[0]..rows[1] {
            for column in columns[0]..columns[1] {
                let [at, own] = [self.round, self.own].map(|all| all.place(column, row));
                let (faces, lines) = (self.faces.of(at), self.lines.of(own));
                let bare = layers.of(at).next().is_none();
                if bare && nothing(&faces) && nothing(&lines) {
                    continue;
                }
                known.clear();
                let mut sum = [0.0; 3];
                for (sample, (face, line)) in faces.into_iter().zip(lines).enumerate() {
                    let colour = if line == What::NOTHING {
                        let own = known.iter().find(|(own, _)| *own == face);
                        let own = own.map(|(_, colour)| *colour).unwrap_or_else(|| {
                            let colour = self.lately.colour(face, [column, row]);
                            known.push((face, colour));
                            colour
                        });
                        over.clear();
                        let here = layers.of(at).filter(|layer| layer.has(sample));
                        over.extend(here.map(|layer| (layer.near(steps(sample)), layer)));
                        over.sort_unstable_by(farther);
                        over.iter()
                            .fold(own, |colour, (_, layer)| layer.look.over(&colour))
                    } else {
                        let at = own.map_or(0, |own| own * SAMPLES + sample);
                        self.colours.get(at).copied().unwrap_or_default()
                    };
                    for (sum, part) in sum.iter_mut().zip(&colour) {
                        *sum += part;
                    }
                }
                let colour = sum.map(|sum| sixteen(sum / SAMPLES as f64));
                out.put([column, row], colour);
            }
        }
    }
}

/// The order in which what is seen through is laid down, by how near each is: the
/// farthest first, and of two at one distance the last drawn.
fn farther(one: &(f64, &Layer), other: &(f64, &Layer)) -> Ordering {
    let near = one.0.total_cmp(&other.0);
    near.then_with(|| other.1.what.cmp(&one.1.what))
}

/// Where a place is from the first sample of a pixel, in steps from one sample to
/// the next.
fn from_first(spot: &Spot, pixel: [i64; 2]) -> [f64; 2] {
    std::array::from_fn(|axis| {
        let parts = i64::from(spot.at[axis]) - pixel[axis] * PARTS - FIRST;
        parts as f64 / NEXT as f64
    })
}
