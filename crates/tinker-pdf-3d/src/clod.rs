//! Shapes, decoded to a resolution (ECMA-363 9.6).
//!
//! A mesh is a base written whole and a run of updates. Each splits one
//! position in two: some of the faces round it go over to the new one, and new
//! faces close the gap between the two. What an update says is written by what
//! the mesh so far leads one to expect, so a mesh is decoded from its base up
//! and no update can be passed over. Point sets and line sets are written the
//! same way, from nothing up.
//!
//! The standard's words leave open how some of an update is read, and a
//! [`Reading`] settles it. A block of updates ends with a nought exactly where
//! its data end, which one that is read wrongly does not, so the file says
//! which reading is its own.

use std::cmp::Reverse;
use std::iter::successors;

use tinker_pdf_math as math;

use crate::bits::{Bits, Context, Numbers};
use crate::budget::Budget;
use crate::scene::{Geometry, Model, Part, Refused, Scene, Shape, Steps};
use crate::u3d::kind;

/// Where a list of corners ends, and what a corner has that names nothing.
const NONE: u32 = u32::MAX;

/// The triangles, the points or the lines of a shape at one resolution.
///
/// It keeps the lists its file has, and each corner names a place in each: two
/// corners that have a position in common need not have a normal in common.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mesh {
    pub shape: Shape,
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    /// Red, green, blue and alpha, each from nought to one as a rule.
    pub diffuse: Vec<[f32; 4]>,
    pub specular: Vec<[f32; 4]>,
    /// Texture coordinates, of which a layer uses as many numbers as its
    /// [`Part`] says.
    pub texture: Vec<[f32; 4]>,
    /// Why it has fewer positions than the file says it has, where that is so:
    /// what there is of it is sound, and what comes after is not.
    pub stopped: Option<Refused>,
    /// The part each triangle, point or line is of.
    parts: Vec<u32>,
    /// The position of each corner, those of one triangle or line together.
    at: Vec<u32>,
    /// The normal and the colours of each. A list is empty where no part has
    /// them.
    normal_at: Vec<u32>,
    diffuse_at: Vec<u32>,
    specular_at: Vec<u32>,
    /// The texture coordinates of each, one for each layer of its part.
    texture_at: Vec<u32>,
    /// Where in that list those of each triangle, point or line end.
    texture_ends: Vec<u32>,
}

/// A corner of a triangle, an end of a line, or a point: where it is in the
/// lists of its [`Mesh`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Corner<'m> {
    pub position: u32,
    pub normal: Option<u32>,
    pub diffuse: Option<u32>,
    pub specular: Option<u32>,
    /// A texture coordinate for each layer of its part.
    pub texture: &'m [u32],
}

impl Mesh {
    /// How many triangles, points or lines it has.
    pub fn len(&self) -> usize {
        self.parts.len()
    }

    /// Whether it has none.
    pub fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }

    /// How many corners each of its triangles, points or lines has.
    pub fn corners(&self) -> usize {
        match self.shape {
            Shape::Mesh => 3,
            Shape::Points => 1,
            Shape::Lines => 2,
        }
    }

    /// The part one of its triangles, points or lines is of, by its place in
    /// [`Geometry::parts`].
    pub fn part(&self, element: usize) -> Option<u32> {
        self.parts.get(element).copied()
    }

    /// One corner of a triangle, a point or a line.
    pub fn corner(&self, element: usize, corner: usize) -> Option<Corner<'_>> {
        if corner >= self.corners() {
            return None;
        }
        let place = element.checked_mul(self.corners())?.checked_add(corner)?;
        let of = |list: &[u32]| list.get(place).copied().filter(|index| *index != NONE);
        Some(Corner {
            position: of(&self.at)?,
            normal: of(&self.normal_at),
            diffuse: of(&self.diffuse_at),
            specular: of(&self.specular_at),
            texture: self.texture_of(place),
        })
    }

    /// The texture coordinates of a corner, by its place among all of them.
    fn texture_of(&self, corner: usize) -> &[u32] {
        let each = self.corners();
        let element = corner / each;
        let end = |element: usize| self.texture_ends.get(element).map(|end| *end as usize);
        let start = element.checked_sub(1).and_then(end).unwrap_or(0);
        let all = end(element).and_then(|end| self.texture_at.get(start..end));
        let all = all.unwrap_or(&[]);
        let layers = all.len() / each;
        let first = corner % each * layers;
        all.get(first..first + layers).unwrap_or(&[])
    }

    /// The box round its positions, along its own axes, by its least corner and
    /// its greatest. A shape without a position that is somewhere has none.
    pub(crate) fn bounds(&self) -> Option<[[f32; 3]; 2]> {
        let mut found: Option<[[f32; 3]; 2]> = None;
        for at in &self.positions {
            if !at.iter().all(|part| part.is_finite()) {
                continue;
            }
            let [least, most] = found.get_or_insert([*at; 2]);
            for ((part, least), most) in at.iter().zip(least).zip(most) {
                *least = least.min(*part);
                *most = most.max(*part);
            }
        }
        found
    }

    /// A box, by its least corner and its greatest: a corner's place among its
    /// positions has a bit for each axis it is at the greater end of. A side of
    /// a box without depth is there once.
    pub(crate) fn cuboid(bounds: [[f32; 3]; 2]) -> Mesh {
        let corner = |corner: usize| -> [f32; 3] {
            std::array::from_fn(|axis| bounds[corner >> axis & 1][axis])
        };
        let [least, most] = bounds;
        let depths = least.iter().zip(&most).map(|(least, most)| least != most);
        let mut at = Vec::new();
        for (axis, deep) in depths.enumerate() {
            // The two axes that come after this one, so that the three of them go
            // round by the right hand.
            let [u, v] = [(axis + 1) % 3, (axis + 2) % 3].map(|axis| 1u32 << axis);
            let greater = 1u32 << axis;
            at.extend([greater, greater | u, greater | u | v]);
            at.extend([greater, greater | u | v, greater | v]);
            if deep {
                at.extend([0, u | v, u]);
                at.extend([0, v, u | v]);
            }
        }
        Mesh {
            positions: (0..8).map(corner).collect(),
            parts: vec![0; at.len() / 3],
            at,
            ..Mesh::default()
        }
    }

    /// A shape whose corners are at these places, which whoever draws it has
    /// himself.
    pub(crate) fn bare(shape: Shape, at: Vec<u32>) -> Mesh {
        let mut mesh = Mesh {
            shape,
            at,
            ..Mesh::default()
        };
        mesh.parts = vec![0; mesh.at.len() / mesh.corners()];
        mesh
    }

    /// What its lists take.
    pub(crate) fn size(&self) -> u64 {
        let threes = [&self.positions, &self.normals].map(Vec::len);
        let fours = [&self.diffuse, &self.specular, &self.texture].map(Vec::len);
        let ones = [
            &self.parts,
            &self.at,
            &self.normal_at,
            &self.diffuse_at,
            &self.specular_at,
            &self.texture_at,
            &self.texture_ends,
        ]
        .map(Vec::len);
        let words = 3 * threes.iter().sum::<usize>()
            + 4 * fours.iter().sum::<usize>()
            + ones.iter().sum::<usize>();
        words as u64 * 4
    }
}

impl Scene<'_> {
    /// A model's triangles, points or lines, with as many positions as
    /// `resolution` says: never fewer than its base has, which comes whole, and
    /// never more than there are. [`Geometry::resolutions`] has both.
    ///
    /// Where a block of the shape is broken or missing the ones before it still
    /// stand, and [`Mesh::stopped`] says why there is no more. What is refused
    /// has nothing that can be used.
    pub fn mesh(
        &self,
        model: &Model,
        resolution: u32,
        budget: &mut Budget,
    ) -> Result<Mesh, Refused> {
        let before = budget.bytes();
        let decoded = self.decoded(model, resolution, budget);
        // It takes more while it is decoded than when it is done.
        budget.settle(before, decoded.as_ref().map_or(0, Mesh::size));
        let mut mesh = decoded?;
        let [_, most] = model.geometry.resolutions;
        let stated = most.min(model.geometry.positions).min(resolution);
        if mesh.stopped.is_none() && mesh.positions.len() < stated as usize {
            // Its blocks are sound, and there are not enough of them.
            mesh.stopped = Some(Refused::CutOff);
        }
        Ok(mesh)
    }

    fn decoded(
        &self,
        model: &Model,
        resolution: u32,
        budget: &mut Budget,
    ) -> Result<Mesh, Refused> {
        let before = budget.bytes();
        let updated = updates(model) > 0;
        let (first, decides) = if updated {
            self.first_reading(model, resolution, budget)
        } else {
            (Reading::LITERAL, false)
        };
        let goal = Goal {
            reading: first,
            blocks: usize::MAX,
            positions: resolution,
            exact: !updated,
        };
        // The readings differ in how an update is read and in nothing else.
        let others = Reading::all().filter(|reading| updated && *reading != first);
        let mut furthest: Option<(Goal, Refused)> = None;
        for reading in [first].into_iter().chain(others) {
            let goal = Goal { reading, ..goal };
            let run = self.run(model, goal, budget);
            let Some(why) = run.stopped else {
                if decides {
                    let _ = self.reading.set(reading);
                }
                if !run.past {
                    return run.shape.finish(budget);
                }
                // The block that has the last position asked for has more. It
                // had to be read to its end to know that it was read rightly.
                budget.settle(before, 0);
                return self.exactly(model, goal, budget);
            };
            budget.settle(before, 0);
            if hopeless(model, run.done, why) {
                return Err(why);
            }
            if furthest.is_none_or(|(goal, _)| run.done > goal.blocks) {
                let blocks = run.done;
                furthest = Some((Goal { blocks, ..goal }, why));
            }
        }
        let Some((goal, why)) = furthest.filter(|(goal, _)| goal.blocks > 0) else {
            return Err(furthest.map_or(Refused::Broken, |(_, why)| why));
        };
        let mut mesh = self.exactly(model, goal, budget)?;
        mesh.stopped = Some(why);
        Ok(mesh)
    }

    /// A model's shape by blocks that are known to be sound.
    fn exactly(&self, model: &Model, goal: Goal, budget: &mut Budget) -> Result<Mesh, Refused> {
        let run = self.run(
            model,
            Goal {
                exact: true,
                ..goal
            },
            budget,
        );
        match run.stopped {
            Some(why) => Err(why),
            None => run.shape.finish(budget),
        }
    }

    /// The reading to try a model's updates under first, and whether how that
    /// goes settles it for the file.
    ///
    /// A small mesh can come out even under a reading that is not its file's.
    /// So the longest run of updates in the file is asked, whichever mesh was
    /// wanted first, and what one mesh is does not hang on which were read
    /// before it. Where the longest is broken or too large the next one is.
    fn first_reading(
        &self,
        model: &Model,
        resolution: u32,
        budget: &mut Budget,
    ) -> (Reading, bool) {
        if let Some(known) = self.reading.get() {
            return (*known, false);
        }
        let models = self.models.iter().map(|(_, model)| model);
        let mut models: Vec<&Model> = models.filter(|model| updates(model) > 0).collect();
        models.sort_by_cached_key(|model| Reverse(updates(model)));
        let longest = models.first();
        if resolution == u32::MAX && longest.is_some_and(|longest| std::ptr::eq(*longest, model)) {
            return (Reading::LITERAL, true);
        }
        let before = budget.bytes();
        for model in models {
            for reading in Reading::all() {
                let goal = Goal {
                    reading,
                    blocks: usize::MAX,
                    positions: u32::MAX,
                    exact: false,
                };
                let Run { done, stopped, .. } = self.run(model, goal, budget);
                budget.settle(before, 0);
                match stopped {
                    None => return (*self.reading.get_or_init(|| reading), false),
                    Some(Refused::TooLong) => return (Reading::LITERAL, false),
                    Some(why) if hopeless(model, done, why) => break,
                    Some(_) => {}
                }
            }
        }
        (*self.reading.get_or_init(|| Reading::LITERAL), false)
    }

    /// Reads a model's blocks, one after another.
    fn run<'s>(&'s self, model: &'s Model, goal: Goal, budget: &mut Budget) -> Run<'s> {
        let mut shape = Builder::new(&model.geometry);
        let mut done = 0;
        let mut past = false;
        let mut stopped = None;
        for (kind, data) in model.blocks.iter().take(goal.blocks) {
            let enough = shape.mesh.positions.len() >= goal.positions as usize;
            if enough && *kind != kind::MESH_BASE {
                break;
            }
            let data = self.bytes.get(data.clone()).unwrap_or(&[]);
            let mut bits = Bits::new(data, self.plain, budget);
            if let Err(why) = shape.block(&mut bits, *kind, goal) {
                stopped = Some(why);
                break;
            }
            done += 1;
            past = *kind != kind::MESH_BASE && shape.mesh.positions.len() > goal.positions as usize;
        }
        Run {
            shape,
            done,
            past,
            stopped,
        }
    }
}

/// How many bytes the updates of a model take in its file.
fn updates(model: &Model) -> usize {
    let blocks = model.blocks.iter();
    let updates = blocks.filter(|(kind, _)| *kind == kind::MESH_UPDATES);
    updates.map(|(_, data)| data.len()).sum()
}

/// Whether another reading would get no further with a model that stopped after
/// so many blocks: what is too large is no smaller under it, and a base is read
/// one way.
fn hopeless(model: &Model, done: usize, why: Refused) -> bool {
    let first = model.blocks.first().map(|(kind, _)| *kind);
    matches!(why, Refused::TooLarge | Refused::TooLong)
        || done == 0 && first == Some(kind::MESH_BASE)
}

/// How far to read a model, and how.
#[derive(Clone, Copy, Debug)]
struct Goal {
    reading: Reading,
    /// So many blocks at the most.
    blocks: usize,
    /// No block after the one that brings it to so many positions.
    positions: u32,
    /// Whether to stop in the middle of that one, and not to find out whether
    /// it comes out even.
    exact: bool,
}

/// What reading a model's blocks came to.
struct Run<'s> {
    shape: Builder<'s>,
    /// How many blocks came out whole.
    done: usize,
    /// Whether the last of them has updates past the positions asked for.
    past: bool,
    /// Why the one after them did not.
    stopped: Option<Refused>,
}

/// How an update is read where the standard's words can be taken more than one
/// way, by the order the ways are tried in. Nought takes them as they stand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Reading(u8);

/// How far what is expected of one face goes on to its neighbours (9.6.1.3.4.7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Spread {
    /// The faces are gone through once, and a neighbour that was told by a
    /// neighbour of its own counts.
    Along,
    /// Only a neighbour that was told by a new face counts.
    Once,
    /// They are gone through until nothing more is told.
    Throughout,
}

/// What a face is expected to do that has the third positions of several new
/// ones (9.6.1.3.4.7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Several {
    /// What they agree on, if they do.
    Agreed,
    /// What the last of them says.
    Last,
    First,
    /// Nothing, whether they agree or not: the rule speaks of one.
    Nothing,
}

impl Reading {
    const LITERAL: Reading = Reading(0);

    fn all() -> impl Iterator<Item = Reading> {
        (0..24).map(Reading)
    }

    /// Whether the split position is in the list of the positions round it. The
    /// faces that use it do use it (9.6.1.3.4.6.4).
    fn lists_split(self) -> bool {
        self.0 % 2 == 0
    }

    fn spread(self) -> Spread {
        [Spread::Along, Spread::Once, Spread::Throughout][usize::from(self.0 / 2 % 3)]
    }

    fn several(self) -> Several {
        [
            Several::Agreed,
            Several::Last,
            Several::First,
            Several::Nothing,
        ][usize::from(self.0 / 6 % 4)]
    }
}

/// The adaptive contexts clause 9.6 names, a number for each of its names.
mod context {
    use crate::bits::Context;

    pub(super) const SHADING: Context = Context(0);
    /// The split position's, where there is none to split.
    pub(super) const ZERO: Context = Context(1);
    pub(super) const FACE_COUNT: Context = Context(2);
    pub(super) const ORIENTATION: Context = Context(3);
    pub(super) const THIRD: Context = Context(4);
    pub(super) const THIRD_LOCAL: Context = Context(5);
    /// The first of five, one for each thing that can be expected of a face.
    pub(super) const STAY_OR_MOVE: usize = 6;
    pub(super) const POSITION_SIGNS: Context = Context(11);
    pub(super) const POSITION: [Context; 3] = [Context(12), Context(13), Context(14)];
    pub(super) const NORMAL_COUNT: Context = Context(15);
    pub(super) const NORMAL_SIGNS: Context = Context(16);
    pub(super) const NORMAL: [Context; 3] = [Context(17), Context(18), Context(19)];
    pub(super) const NORMAL_LOCAL: Context = Context(20);
    pub(super) const POINT_COUNT: Context = Context(21);
    pub(super) const LINE_COUNT: Context = Context(22);

    /// The contexts of one kind of thing that corners name.
    pub(super) struct Contexts {
        /// How many a mesh's update brings, and what one is written with.
        pub(super) count: Context,
        pub(super) signs: Context,
        pub(super) sizes: [Context; 4],
        /// Of a corner that goes over to the new position: whether it keeps its
        /// own, what kind of place the other is, and the place, among the new
        /// ones, in the short list or in the whole one.
        pub(super) keep: Context,
        pub(super) change: Context,
        pub(super) places: [Context; 3],
        /// Of a new face: which corners have what that of the face before had,
        /// what kind of place another has, and the place, in the short list or
        /// in the whole one.
        pub(super) same: Context,
        pub(super) from: Context,
        pub(super) at: [Context; 2],
        /// Of a point or an end of a line: whether it has the last one again.
        pub(super) again: Context,
    }

    /// Colours of both kinds are the same steps in the same contexts, and a new
    /// face names them in the same ones too.
    const COLOUR: [Context; 4] = [Context(23), Context(24), Context(25), Context(26)];

    pub(super) const DIFFUSE: Contexts = Contexts {
        count: Context(27),
        signs: Context(28),
        sizes: COLOUR,
        keep: Context(29),
        change: Context(30),
        places: [Context(31), Context(32), Context(33)],
        same: Context(34),
        from: Context(35),
        at: [Context(36), Context(37)],
        again: Context(38),
    };

    pub(super) const SPECULAR: Contexts = Contexts {
        count: Context(39),
        signs: Context(40),
        sizes: COLOUR,
        keep: Context(41),
        change: Context(42),
        places: [Context(43), Context(44), Context(45)],
        again: Context(46),
        ..DIFFUSE
    };

    pub(super) const TEXTURE: Contexts = Contexts {
        count: Context(47),
        signs: Context(48),
        sizes: [Context(49), Context(50), Context(51), Context(52)],
        keep: Context(53),
        change: Context(54),
        places: [Context(55), Context(56), Context(57)],
        same: Context(58),
        from: Context(59),
        at: [Context(60), Context(61)],
        again: Context(58),
    };
}

/// A kind of thing a corner names beside its position and its normal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Of {
    Diffuse,
    Specular,
    /// A texture coordinate, by its layer.
    Texture(usize),
}

impl Of {
    /// Which of the three lists it is in.
    fn list(self) -> usize {
        match self {
            Of::Diffuse => 0,
            Of::Specular => 1,
            Of::Texture(_) => 2,
        }
    }

    fn contexts(self) -> &'static context::Contexts {
        [&context::DIFFUSE, &context::SPECULAR, &context::TEXTURE][self.list()]
    }

    /// What the corners of a part name, in the order they are written in.
    fn all(part: &Part) -> impl Iterator<Item = Of> + '_ {
        let colours = [
            part.diffuse.then_some(Of::Diffuse),
            part.specular.then_some(Of::Specular),
        ];
        let layers = 0..part.layers.len();
        colours.into_iter().flatten().chain(layers.map(Of::Texture))
    }
}

/// A corner on its way into the lists: its position, its normal and its two
/// colours, [`NONE`] where it has none.
#[derive(Clone, Copy, Debug)]
struct Vertex {
    position: u32,
    normal: u32,
    colours: [u32; 2],
}

impl Vertex {
    fn at(position: u32) -> Vertex {
        Vertex {
            position,
            normal: NONE,
            colours: [NONE; 2],
        }
    }
}

/// A face an update brings, before it is said what its corners name.
#[derive(Clone, Copy, Debug)]
struct NewFace {
    part: u32,
    /// Whether the new position comes before the split one in its winding
    /// order: the standard's right orientation.
    right: bool,
    /// Its position beside the split one and the new one.
    third: u32,
}

/// What an update may name by a place in a short list: what the corners at one
/// position named before it, the largest index first.
#[derive(Default)]
struct Lists(Vec<(u32, Of, Vec<u32>)>);

impl Lists {
    fn of(
        &mut self,
        shape: &Builder<'_>,
        position: u32,
        of: Of,
        budget: &mut Budget,
    ) -> Result<&[u32], Refused> {
        budget.step(self.0.len() as u64)?;
        let known = self
            .0
            .iter()
            .position(|one| (one.0, one.1) == (position, of));
        let place = match known {
            Some(place) => place,
            None => {
                let list = shape.used(position, of, budget)?;
                self.0.push((position, of, list));
                self.0.len() - 1
            }
        };
        Ok(self.0.get(place).map_or(&[], |one| &one.2))
    }
}

/// The entry at an index, which data that names one past the end breaks.
fn at<T: Copy>(list: &[T], index: u32) -> Result<T, Refused> {
    list.get(index as usize).copied().ok_or(Refused::Broken)
}

/// A shape as far as it is decoded.
struct Builder<'s> {
    parts: &'s [Part],
    steps: Steps,
    /// Whether its corners have normals, the two colours and texture
    /// coordinates, any of them.
    has_normals: bool,
    has: [bool; 3],
    mesh: Mesh,
    /// Whether the three lists after this one are kept. Only what is updated
    /// needs them.
    linked: bool,
    /// The last corner at each position, and the one before each corner at its
    /// position. A later corner comes first, always.
    last: Vec<u32>,
    before: Vec<u32>,
    /// Which of the normals of a mesh are still no more than how they differ
    /// from the ones expected: at each position, the first and how many.
    ///
    /// What is expected of them is told by the faces round the position, which
    /// are the same at the end as when they were last written: whatever changes
    /// them writes the normals anew. So it is worked out once and at the end.
    differing: Vec<[u32; 2]>,
    /// What the corners of the last new face that named a thing of each kind
    /// named: the split one, the new one and the third.
    named: [[u32; 3]; 3],
}

impl<'s> Builder<'s> {
    fn new(geometry: &'s Geometry) -> Builder<'s> {
        let parts = geometry.parts.as_slice();
        Builder {
            parts,
            steps: geometry.steps,
            has_normals: !geometry.without_normals,
            has: [
                parts.iter().any(|part| part.diffuse),
                parts.iter().any(|part| part.specular),
                parts.iter().any(|part| !part.layers.is_empty()),
            ],
            mesh: Mesh {
                shape: geometry.shape,
                ..Mesh::default()
            },
            linked: false,
            last: Vec::new(),
            before: Vec::new(),
            differing: Vec::new(),
            named: [[0; 3]; 3],
        }
    }

    /// Reads one block of the shape, from its counts on.
    fn block(&mut self, bits: &mut Bits<'_>, kind: u32, goal: Goal) -> Result<(), Refused> {
        if kind == kind::MESH_BASE {
            return if self.mesh.positions.is_empty() {
                self.base(bits)
            } else {
                Err(Refused::Broken)
            };
        }
        let [start, end] = [bits.u32()?, bits.u32()?];
        if start as usize != self.mesh.positions.len() {
            return Err(Refused::Broken);
        }
        self.link_all(bits.budget)?;
        for position in start..end {
            if goal.exact && position >= goal.positions {
                return Ok(());
            }
            if kind == kind::MESH_UPDATES {
                self.split(bits, goal.reading)?;
            } else {
                self.next(bits)?;
            }
        }
        if kind == kind::MESH_UPDATES && !goal.exact && !bits.ended() {
            return Err(Refused::Broken);
        }
        Ok(())
    }

    /// The mesh with the fewest positions, written whole (9.6.1.2).
    fn base(&mut self, bits: &mut Bits<'_>) -> Result<(), Refused> {
        let [faces, positions, normals] = [bits.u32()?, bits.u32()?, bits.u32()?];
        let counts = [bits.u32()?, bits.u32()?, bits.u32()?];
        for (list, count) in [
            (&mut self.mesh.positions, positions),
            (&mut self.mesh.normals, normals),
        ] {
            for _ in 0..count {
                bits.budget.keep::<[f32; 3]>()?;
                list.push(bits.floats()?);
            }
        }
        for (list, count) in [
            &mut self.mesh.diffuse,
            &mut self.mesh.specular,
            &mut self.mesh.texture,
        ]
        .into_iter()
        .zip(counts)
        {
            for _ in 0..count {
                bits.budget.keep::<[f32; 4]>()?;
                list.push(bits.floats()?);
            }
        }
        let mut texture = Vec::new();
        for _ in 0..faces {
            let (part, of) = self.part(bits)?;
            let mut corners = [Vertex::at(NONE); 3];
            texture.clear();
            for corner in &mut corners {
                corner.position = bits.under(positions)?;
                if self.has_normals {
                    corner.normal = bits.under(normals)?;
                }
                for of in Of::all(of) {
                    let index = bits.under(counts[of.list()])?;
                    match corner.colours.get_mut(of.list()) {
                        Some(colour) => *colour = index,
                        None => texture.push(index),
                    }
                }
            }
            self.add(part, &corners, &texture, bits.budget)?;
        }
        Ok(())
    }

    /// The part the next triangle, point or line is of.
    fn part(&self, bits: &mut Bits<'_>) -> Result<(u32, &'s Part), Refused> {
        let place = bits.adaptive_u32(context::SHADING)?;
        let part = self.parts.get(place as usize).ok_or(Refused::Broken)?;
        Ok((place, part))
    }

    /// One update of a mesh, which splits a position in two (9.6.1.3.4).
    ///
    /// All of it but the normals is read before any of it is done: what it says
    /// it says of the mesh before it.
    fn split(&mut self, bits: &mut Bits<'_>, reading: Reading) -> Result<(), Refused> {
        let before = bits.budget.bytes();
        let new = self.mesh.positions.len() as u32;
        let split = if new == 0 {
            // There is none to split, and the number says nothing.
            bits.adaptive_u32(context::ZERO)?;
            NONE
        } else {
            bits.under(new)?
        };
        let mut lists = Lists::default();

        // The colours and the texture coordinates it brings. A coordinate's
        // layer is not known here, and the first one's stand in for it.
        let firsts = [
            self.mesh.diffuse.len(),
            self.mesh.specular.len(),
            self.mesh.texture.len(),
        ]
        .map(|len| len as u32);
        let mut brought = 0;
        for of in [Of::Diffuse, Of::Specular, Of::Texture(0)] {
            for _ in 0..bits.adaptive_u16(of.contexts().count)? {
                self.bring(bits, &mut lists, split, of)?;
                brought += size_of::<[f32; 4]>() as u64;
            }
        }

        let faces = self.elements_at(split, bits.budget)?;
        let fresh = self.new_faces(bits, reading, split, &faces)?;

        // Which of the faces round the split position go over to the new one,
        // and what of their corners there changes with it.
        let expected = self.expected(&faces, &fresh, reading, bits.budget)?;
        let mut moving = Vec::new();
        for (corner, expected) in faces.iter().zip(expected) {
            match bits.adaptive_u8(Context(context::STAY_OR_MOVE + expected as usize))? {
                0 => {}
                1 => moving.push(*corner),
                _ => return Err(Refused::Broken),
            }
        }
        let mut changes = Vec::new();
        for corner in &moving {
            let part = at(&self.mesh.parts, corner / 3)?;
            let part = self.parts.get(part as usize).ok_or(Refused::Broken)?;
            for of in Of::all(part) {
                if let Some(to) = self.change(bits, &mut lists, split, of, firsts)? {
                    bits.budget.keep::<(u32, Of, u32)>()?;
                    changes.push((*corner, of, to));
                }
            }
        }

        // What the corners of the new faces name.
        let mut whole = Vec::new();
        for face in fresh.iter().copied() {
            let part = self.parts.get(face.part as usize);
            let mut corners = [split, new, face.third].map(Vertex::at);
            let mut layers = Vec::new();
            for of in Of::all(part.ok_or(Refused::Broken)?) {
                let named = self.new_corners(bits, &mut lists, split, face.third, of)?;
                if let Of::Texture(_) = of {
                    // Once by layer and once by corner.
                    bits.budget.keep::<[[u32; 3]; 2]>()?;
                    layers.push(named);
                    continue;
                }
                for (corner, index) in corners.iter_mut().zip(named) {
                    corner.colours[of.list()] = index;
                }
            }
            let order = if face.right { [1, 0, 2] } else { [0, 1, 2] };
            let texture = order.map(|corner| layers.iter().map(move |layer| layer[corner]));
            let texture: Vec<u32> = texture.into_iter().flatten().collect();
            bits.budget.keep::<(u32, [Vertex; 3], Vec<u32>)>()?;
            whole.push((face.part, order.map(|corner| corners[corner]), texture));
        }

        let from = if split == NONE {
            [0.0; 3]
        } else {
            at(&self.mesh.positions, split)?
        };
        let position = bits.differing(
            context::POSITION_SIGNS,
            context::POSITION,
            from,
            self.steps.position,
        )?;
        let read = bits.budget.bytes();

        if self.has_normals && fresh.is_empty() && !moving.is_empty() {
            // Faces leave the split position, and none that is left has both, so
            // its normals are not written anew. They are told by the faces they
            // were written for.
            self.settle_normals(split, bits.budget)?;
        }
        self.add_position(position, bits.budget)?;
        self.move_corners(split, new, &moving);
        for (corner, of, to) in changes {
            self.rename(corner, of, to);
        }
        for (part, corners, texture) in whole {
            self.add(part, &corners, &texture, bits.budget)?;
        }
        if self.has_normals {
            self.new_normals(bits, new)?;
        }
        // What was held only to read it goes.
        let added = read - bits.budget.bytes();
        bits.budget.settle(before, brought + added);
        Ok(())
    }

    /// Reads a colour or a texture coordinate, which is expected to be the
    /// middle of those named at the split position, and puts it in its list.
    fn bring(
        &mut self,
        bits: &mut Bits<'_>,
        lists: &mut Lists,
        split: u32,
        of: Of,
    ) -> Result<(), Refused> {
        let mut middle = [0.0f64; 4];
        let used = lists.of(self, split, of, bits.budget)?;
        bits.budget.step(used.len() as u64)?;
        for index in used {
            let value = at(self.values(of), *index)?;
            for (sum, one) in middle.iter_mut().zip(value) {
                *sum += f64::from(one);
            }
        }
        let count = used.len().max(1) as f64;
        let middle = middle.map(|sum| (sum / count) as f32);

        let step = match of {
            Of::Diffuse => self.steps.diffuse,
            Of::Specular => self.steps.specular,
            Of::Texture(_) => self.steps.texture,
        };
        let contexts = of.contexts();
        bits.budget.keep::<[f32; 4]>()?;
        let value = bits.differing(contexts.signs, contexts.sizes, middle, step)?;
        match of {
            Of::Diffuse => self.mesh.diffuse.push(value),
            Of::Specular => self.mesh.specular.push(value),
            Of::Texture(_) => self.mesh.texture.push(value),
        }
        Ok(())
    }

    fn values(&self, of: Of) -> &[[f32; 4]] {
        match of {
            Of::Diffuse => &self.mesh.diffuse,
            Of::Specular => &self.mesh.specular,
            Of::Texture(_) => &self.mesh.texture,
        }
    }

    /// The faces an update brings, as far as their positions (9.6.1.3.4.6).
    fn new_faces(
        &self,
        bits: &mut Bits<'_>,
        reading: Reading,
        split: u32,
        faces: &[u32],
    ) -> Result<Vec<NewFace>, Refused> {
        let mut round: Option<Vec<u32>> = None;
        let mut fresh = Vec::new();
        for _ in 0..bits.adaptive_u32(context::FACE_COUNT)? {
            let (part, _) = self.part(bits)?;
            let right = match bits.adaptive_u8(context::ORIENTATION)? {
                1 => false,
                2 => true,
                _ => return Err(Refused::Broken),
            };
            let third = match bits.adaptive_u8(context::THIRD)? {
                1 => {
                    let list = match round.take() {
                        Some(list) => list,
                        None => self.positions_round(split, faces, reading, bits.budget)?,
                    };
                    let third = at(&list, bits.adaptive_u32(context::THIRD_LOCAL)?)?;
                    round = Some(list);
                    third
                }
                2 => bits.under(self.mesh.positions.len() as u32)?,
                _ => return Err(Refused::Broken),
            };
            bits.budget.keep::<NewFace>()?;
            fresh.push(NewFace { part, right, third });
        }
        Ok(fresh)
    }

    /// The positions the faces round the split one use, the largest index first
    /// (9.6.1.3.4.6.4).
    fn positions_round(
        &self,
        split: u32,
        faces: &[u32],
        reading: Reading,
        budget: &mut Budget,
    ) -> Result<Vec<u32>, Refused> {
        budget.step(faces.len() as u64)?;
        let mut round = Vec::new();
        for corner in faces {
            round.extend(self.others(*corner)?);
        }
        if reading.lists_split() && !faces.is_empty() {
            round.push(split);
        } else {
            round.retain(|position| *position != split);
        }
        largest_first(&mut round);
        Ok(round)
    }

    /// What each face round the split position is expected to do: 0 is nothing,
    /// 1 to move and 2 to stay by a new face, 3 to move and 4 to stay by a
    /// neighbour (9.6.1.3.4.7).
    fn expected(
        &self,
        faces: &[u32],
        fresh: &[NewFace],
        reading: Reading,
        budget: &mut Budget,
    ) -> Result<Vec<u8>, Refused> {
        const MOVE: u8 = 1;
        const STAY: u8 = 2;
        budget.step((faces.len() as u64).saturating_mul(1 + fresh.len() as u64))?;
        // The edges the faces have in common, by the position at the other end:
        // how many of the faces at each are expected to move, and to stay.
        let mut edges = Vec::new();
        let mut others = Vec::new();
        for corner in faces {
            let two = self.others(*corner)?;
            edges.extend(two);
            others.push(two);
        }
        largest_first(&mut edges);
        let edge = |position: u32| edges.binary_search_by(|one| position.cmp(one));
        let mut told = vec![[0u32; 2]; edges.len()];
        let tell = |told: &mut Vec<[u32; 2]>, two: [u32; 2], expected: u8| {
            for position in two {
                if let Some(count) = edge(position).ok().and_then(|at| told.get_mut(at)) {
                    count[usize::from(expected == STAY)] += 1;
                }
            }
        };

        // By the new faces: one that lies to the left of the edge has the faces
        // on the one side of it move, and one to the right those on the other.
        let mut expected = vec![0; faces.len()];
        let mut by_a_new_face = vec![false; faces.len()];
        for ((face, by_one), [next, previous]) in
            expected.iter_mut().zip(&mut by_a_new_face).zip(&others)
        {
            let mut says = fresh.iter().flat_map(|one| {
                let after = (one.third == *next).then_some(if one.right { STAY } else { MOVE });
                let before =
                    (one.third == *previous).then_some(if one.right { MOVE } else { STAY });
                [after, before].into_iter().flatten()
            });
            let Some(first) = says.next() else {
                continue;
            };
            *by_one = true;
            let mut count = 1;
            let mut last = first;
            let mut agreed = true;
            for one in says {
                count += 1;
                last = one;
                agreed &= one == first;
            }
            *face = match reading.several() {
                Several::Agreed if agreed => first,
                Several::Last => last,
                Several::First => first,
                Several::Nothing if count == 1 => first,
                Several::Agreed | Several::Nothing => 0,
            };
            if *face != 0 {
                tell(&mut told, [*next, *previous], *face);
            }
        }

        // And the others by their neighbours, where those agree.
        loop {
            budget.step(faces.len() as u64)?;
            let mut more = false;
            for ((face, by_one), two) in expected.iter_mut().zip(&by_a_new_face).zip(&others) {
                if *by_one || *face != 0 {
                    continue;
                }
                let near = two.map(|position| {
                    let count = edge(position).ok().and_then(|at| told.get(at));
                    count.copied().unwrap_or([0; 2])
                });
                let [moving, staying] = [0, 1].map(|which| near.iter().any(|one| one[which] > 0));
                if moving == staying {
                    continue;
                }
                let one = if moving { MOVE } else { STAY };
                *face = one + 2;
                more = true;
                if reading.spread() != Spread::Once {
                    tell(&mut told, *two, one);
                }
            }
            if !more || reading.spread() != Spread::Throughout {
                break;
            }
        }
        Ok(expected)
    }

    /// What a corner that goes over to the new position names from then on, or
    /// nothing where it keeps what it has (9.6.1.3.4.8).
    fn change(
        &self,
        bits: &mut Bits<'_>,
        lists: &mut Lists,
        split: u32,
        of: Of,
        firsts: [u32; 3],
    ) -> Result<Option<u32>, Refused> {
        let contexts = of.contexts();
        match bits.adaptive_u8(contexts.keep)? {
            1 => {}
            2 => return Ok(None),
            _ => return Err(Refused::Broken),
        }
        let kind = bits.adaptive_u8(contexts.change)?;
        let context = kind
            .checked_sub(1)
            .and_then(|at| contexts.places.get(usize::from(at)));
        let place = bits.adaptive_u32(*context.ok_or(Refused::Broken)?)?;
        let to = match kind {
            1 => place
                .checked_add(firsts[of.list()])
                .ok_or(Refused::Broken)?,
            2 => at(lists.of(self, split, of, bits.budget)?, place)?,
            _ => place,
        };
        at(self.values(of), to)?;
        Ok(Some(to))
    }

    /// What the corners of a new face name: the split one, the new one and the
    /// third (9.6.1.3.4.9).
    fn new_corners(
        &mut self,
        bits: &mut Bits<'_>,
        lists: &mut Lists,
        split: u32,
        third: u32,
        of: Of,
    ) -> Result<[u32; 3], Refused> {
        let contexts = of.contexts();
        let same = bits.adaptive_u8(contexts.same)?;
        if same > 7 {
            return Err(Refused::Broken);
        }
        let mut named = self.named[of.list()];
        for (corner, position) in [split, split, third].into_iter().enumerate() {
            if same >> corner & 1 == 0 {
                named[corner] = match bits.adaptive_u8(contexts.from)? {
                    2 => {
                        let place = bits.adaptive_u32(contexts.at[0])?;
                        at(lists.of(self, position, of, bits.budget)?, place)?
                    }
                    3 => bits.adaptive_u32(contexts.at[1])?,
                    _ => return Err(Refused::Broken),
                };
            }
            at(self.values(of), named[corner])?;
        }
        self.named[of.list()] = named;
        Ok(named)
    }

    /// The normals at the new position and at every other one of the faces that
    /// have it (9.6.1.3.4.11).
    fn new_normals(&mut self, bits: &mut Bits<'_>, new: u32) -> Result<(), Refused> {
        let mut near = vec![new];
        for corner in self.elements_at(new, bits.budget)? {
            near.extend(self.others(corner)?);
        }
        largest_first(&mut near);
        for position in near {
            let count = bits.adaptive_u32(context::NORMAL_COUNT)?;
            // Every face at the position is given one of these, so those that
            // were written for it before are nobody's, and their places free.
            let known = self.differing.get(position as usize).copied();
            let first = match known {
                Some([first, room]) if first != NONE && count <= room => first,
                _ => self.mesh.normals.len() as u32,
            };
            for place in (first as usize..).take(count as usize) {
                let normal = bits.differing(
                    context::NORMAL_SIGNS,
                    context::NORMAL,
                    [0.0; 3],
                    self.steps.normal,
                )?;
                match self.mesh.normals.get_mut(place) {
                    Some(free) => *free = normal,
                    None => {
                        bits.budget.keep::<[f32; 3]>()?;
                        self.mesh.normals.push(normal);
                    }
                }
            }
            for corner in self.elements_at(position, bits.budget)? {
                let place = bits.adaptive_u32(context::NORMAL_LOCAL)?;
                if place >= count {
                    return Err(Refused::Broken);
                }
                let face = corner - corner % 3;
                for corner in face..face + 3 {
                    if self.mesh.at.get(corner as usize) == Some(&position) {
                        if let Some(normal) = self.mesh.normal_at.get_mut(corner as usize) {
                            *normal = first + place;
                        }
                    }
                }
            }
            if let Some(differing) = self.differing.get_mut(position as usize) {
                *differing = [first, count];
            }
        }
        Ok(())
    }

    /// Adds what was expected of the normals at a position to how they differ
    /// from it: the normals of the faces there, the nearest merged until there
    /// are no more than were written (9.6.1.3.4.11.1).
    fn settle_normals(&mut self, position: u32, budget: &mut Budget) -> Result<(), Refused> {
        let Some(differing) = self.differing.get_mut(position as usize) else {
            return Ok(());
        };
        let [first, count] = std::mem::replace(differing, [NONE, 0]);
        if first == NONE || count == 0 {
            return Ok(());
        }
        let mut expected = Vec::new();
        for corner in self.elements_at(position, budget)? {
            expected.push(self.facing(corner)?);
        }
        let expected = merged(expected, count as usize, budget)?;
        let written = self.mesh.normals.iter_mut().skip(first as usize);
        for (normal, expected) in written.zip(expected) {
            for (one, expected) in normal.iter_mut().zip(expected) {
                *one = (expected + f64::from(*one)) as f32;
            }
        }
        Ok(())
    }

    /// The way the face of a corner looks, by the right hand round its corners.
    /// A face of no size looks nowhere.
    fn facing(&self, corner: u32) -> Result<[f64; 3], Refused> {
        let first = corner - corner % 3;
        let mut places = [[0.0; 3]; 3];
        for (place, corner) in places.iter_mut().zip(first..) {
            let position = at(&self.mesh.at, corner)?;
            *place = at(&self.mesh.positions, position)?.map(f64::from);
        }
        let [a, b, c] = places;
        Ok(unit(cross(minus(b, a), minus(c, a))))
    }

    /// One position of a set of points or of lines, and the points there or the
    /// lines that end there (9.6.2.2.4, 9.6.3.2.4).
    fn next(&mut self, bits: &mut Bits<'_>) -> Result<(), Refused> {
        let before = bits.budget.bytes();
        let new = self.mesh.positions.len() as u32;
        let place = bits.under(new.max(1))?;
        let (split, from) = match self.mesh.positions.get(place as usize) {
            Some(from) => (place, *from),
            None => (NONE, [0.0; 3]),
        };
        let position = bits.differing(
            context::POSITION_SIGNS,
            context::POSITION,
            from,
            self.steps.position,
        )?;

        // Its normals, each expected to be the middle of those at the split one.
        let normals = bits.adaptive_u32(context::NORMAL_COUNT)?;
        let first = self.mesh.normals.len() as u32;
        if normals > 0 {
            let middle = self.middle_normal(split, bits.budget)?;
            for _ in 0..normals {
                bits.budget.keep::<[f32; 3]>()?;
                let normal = bits.differing(
                    context::NORMAL_SIGNS,
                    context::NORMAL,
                    middle,
                    self.steps.normal,
                )?;
                self.mesh.normals.push(normal);
            }
        }

        let mut brought = u64::from(normals) * size_of::<[f32; 3]>() as u64;
        let mut lists = Lists::default();
        let mut whole = Vec::new();
        let lines = self.mesh.shape == Shape::Lines;
        let count = if lines {
            context::LINE_COUNT
        } else {
            context::POINT_COUNT
        };
        for _ in 0..bits.adaptive_u32(count)? {
            let (part, of) = self.part(bits)?;
            let mut ends = Vec::new();
            if lines {
                ends.push(Vertex::at(bits.under(new)?));
            }
            ends.push(Vertex::at(new));
            let mut texture = Vec::new();
            for end in &mut ends {
                let place = bits.adaptive_u32(context::NORMAL_LOCAL)?;
                if place < normals {
                    end.normal = first + place;
                } else if normals > 0 {
                    return Err(Refused::Broken);
                }
                for of in Of::all(of) {
                    match bits.adaptive_u8(of.contexts().again)? {
                        0 => {
                            self.bring(bits, &mut lists, split, of)?;
                            brought += size_of::<[f32; 4]>() as u64;
                        }
                        2 => {}
                        _ => return Err(Refused::Broken),
                    }
                    let last = self.values(of).len().checked_sub(1);
                    let last = last.ok_or(Refused::Broken)? as u32;
                    match end.colours.get_mut(of.list()) {
                        Some(colour) => *colour = last,
                        None => {
                            bits.budget.keep::<u32>()?;
                            texture.push(last);
                        }
                    }
                }
            }
            bits.budget.keep::<(u32, [Vertex; 3], Vec<u32>)>()?;
            whole.push((part, ends, texture));
        }
        let read = bits.budget.bytes();
        self.add_position(position, bits.budget)?;
        for (part, ends, texture) in whole {
            self.add(part, &ends, &texture, bits.budget)?;
        }
        let added = read - bits.budget.bytes();
        bits.budget.settle(before, brought + added);
        Ok(())
    }

    /// The middle of the normals at a position, on the ball all of them reach.
    fn middle_normal(&self, position: u32, budget: &mut Budget) -> Result<[f32; 3], Refused> {
        let mut used = Vec::new();
        for corner in self.corners_at(position) {
            budget.step(1)?;
            used.extend(self.mesh.normal_at.get(corner as usize));
        }
        used.retain(|normal| *normal != NONE);
        largest_first(&mut used);
        let mut middle = [0.0; 3];
        for (before, normal) in used.into_iter().enumerate() {
            let normal = unit(at(&self.mesh.normals, normal)?.map(f64::from));
            middle = between(middle, normal, 1.0 / (before + 1) as f64);
        }
        Ok(middle.map(|one| one as f32))
    }

    /// Puts a triangle, a point or a line in its lists.
    fn add(
        &mut self,
        part: u32,
        corners: &[Vertex],
        texture: &[u32],
        budget: &mut Budget,
    ) -> Result<(), Refused> {
        let [diffuse, specular, layers] = self.has;
        let lists = [true, self.has_normals, diffuse, specular, self.linked];
        let each = lists.into_iter().filter(|has| *has).count();
        let words = 1 + corners.len() * each + usize::from(layers) + texture.len();
        budget.hold(words as u64 * 4)?;

        let mesh = &mut self.mesh;
        mesh.parts.push(part);
        for corner in corners {
            let place = mesh.at.len() as u32;
            mesh.at.push(corner.position);
            if self.has_normals {
                mesh.normal_at.push(corner.normal);
            }
            if diffuse {
                mesh.diffuse_at.push(corner.colours[0]);
            }
            if specular {
                mesh.specular_at.push(corner.colours[1]);
            }
            if self.linked {
                let last = self.last.get_mut(corner.position as usize);
                let last = last.ok_or(Refused::Broken)?;
                self.before.push(std::mem::replace(last, place));
            }
        }
        if layers {
            mesh.texture_at.extend(texture);
            mesh.texture_ends.push(mesh.texture_at.len() as u32);
        }
        Ok(())
    }

    fn add_position(&mut self, position: [f32; 3], budget: &mut Budget) -> Result<(), Refused> {
        budget.keep::<([f32; 3], u32, [u32; 2])>()?;
        self.mesh.positions.push(position);
        self.last.push(NONE);
        self.differing.push([NONE, 0]);
        Ok(())
    }

    /// Makes the lists an update goes by, of what is there without them.
    fn link_all(&mut self, budget: &mut Budget) -> Result<(), Refused> {
        if self.linked {
            return Ok(());
        }
        self.linked = true;
        let [positions, corners] = [self.mesh.positions.len(), self.mesh.at.len()];
        budget.hold(positions as u64 * 12 + corners as u64 * 4)?;
        self.last = vec![NONE; positions];
        self.differing = vec![[NONE, 0]; positions];
        for (corner, position) in self.mesh.at.iter().enumerate() {
            let last = self.last.get_mut(*position as usize);
            let last = last.ok_or(Refused::Broken)?;
            self.before.push(std::mem::replace(last, corner as u32));
        }
        Ok(())
    }

    /// The corners at a position, the last first.
    fn corners_at(&self, position: u32) -> impl Iterator<Item = u32> + '_ {
        let known = |corner: Option<&u32>| corner.copied().filter(|corner| *corner != NONE);
        let last = known(self.last.get(position as usize));
        successors(last, move |corner| known(self.before.get(*corner as usize)))
    }

    /// The triangles that have a corner at a position, the last first, each by
    /// that corner. One with two corners there is one, by the first of them.
    fn elements_at(&self, position: u32, budget: &mut Budget) -> Result<Vec<u32>, Refused> {
        let mut found: Vec<u32> = Vec::new();
        for corner in self.corners_at(position) {
            budget.step(1)?;
            match found.last_mut() {
                Some(last) if *last / 3 == corner / 3 => *last = corner,
                _ => found.push(corner),
            }
        }
        Ok(found)
    }

    /// The positions of the other two corners of a triangle: the next in its
    /// winding order, and the one before.
    fn others(&self, corner: u32) -> Result<[u32; 2], Refused> {
        let first = corner - corner % 3;
        let place = |after: u32| at(&self.mesh.at, first + (corner + after) % 3);
        Ok([place(1)?, place(2)?])
    }

    /// What the corners at a position name of one kind, each once and the
    /// largest index first.
    fn used(&self, position: u32, of: Of, budget: &mut Budget) -> Result<Vec<u32>, Refused> {
        let mut used = Vec::new();
        for corner in self.corners_at(position) {
            budget.step(1)?;
            budget.keep::<u32>()?;
            let corner = corner as usize;
            used.extend(match of {
                Of::Diffuse => self.mesh.diffuse_at.get(corner),
                Of::Specular => self.mesh.specular_at.get(corner),
                Of::Texture(layer) => self.mesh.texture_of(corner).get(layer),
            });
        }
        used.retain(|index| *index != NONE);
        largest_first(&mut used);
        Ok(used)
    }

    /// Takes corners, which come as [`Builder::elements_at`] gives them, from
    /// one position to another that has none.
    fn move_corners(&mut self, from: u32, to: u32, moving: &[u32]) {
        let corners: Vec<u32> = self.corners_at(from).collect();
        // The corner that comes before the next one in either list.
        let mut behind = [NONE; 2];
        let mut moving = moving.iter().peekable();
        for position in [from, to] {
            if let Some(last) = self.last.get_mut(position as usize) {
                *last = NONE;
            }
        }
        for corner in corners {
            let moves = moving.next_if_eq(&&corner).is_some();
            let position = if moves { to } else { from };
            if let Some(at) = self.mesh.at.get_mut(corner as usize) {
                *at = position;
            }
            let behind = &mut behind[usize::from(moves)];
            let link = if *behind == NONE {
                self.last.get_mut(position as usize)
            } else {
                self.before.get_mut(*behind as usize)
            };
            if let Some(link) = link {
                *link = corner;
            }
            if let Some(link) = self.before.get_mut(corner as usize) {
                *link = NONE;
            }
            *behind = corner;
        }
    }

    /// Has a corner name another of one kind.
    fn rename(&mut self, corner: u32, of: Of, to: u32) {
        let corner = corner as usize;
        let named = match of {
            Of::Diffuse => self.mesh.diffuse_at.get_mut(corner),
            Of::Specular => self.mesh.specular_at.get_mut(corner),
            Of::Texture(layer) => {
                let each = self.mesh.corners();
                let layers = self.mesh.texture_of(corner).len();
                let first = (corner / each).checked_sub(1);
                let first = first.and_then(|element| self.mesh.texture_ends.get(element));
                let first = first.copied().unwrap_or(0) as usize;
                let place = first + corner % each * layers + layer;
                self.mesh.texture_at.get_mut(place)
            }
        };
        if let Some(named) = named {
            *named = to;
        }
    }

    /// The mesh, with nothing in it that only its updates went by.
    fn finish(mut self, budget: &mut Budget) -> Result<Mesh, Refused> {
        if self.linked && self.mesh.shape == Shape::Mesh && self.has_normals {
            for position in 0..self.differing.len() as u32 {
                self.settle_normals(position, budget)?;
            }
            self.drop_normals(budget)?;
        }
        Ok(self.mesh)
    }

    /// Drops the normals no corner has any more, which an update that wrote a
    /// position's anew left behind.
    fn drop_normals(&mut self, budget: &mut Budget) -> Result<(), Refused> {
        budget.step(self.mesh.normals.len() as u64)?;
        let mut places = vec![NONE; self.mesh.normals.len()];
        for normal in &self.mesh.normal_at {
            if let Some(place) = places.get_mut(*normal as usize) {
                *place = 0;
            }
        }
        let kept = places.iter_mut().filter(|place| **place != NONE);
        for (at, place) in kept.enumerate() {
            *place = at as u32;
        }
        let mut places_of = places.iter();
        let normals = &mut self.mesh.normals;
        normals.retain(|_| places_of.next().is_some_and(|place| *place != NONE));
        for normal in &mut self.mesh.normal_at {
            *normal = places.get(*normal as usize).copied().unwrap_or(NONE);
        }
        Ok(())
    }
}

/// Puts a list of indices the largest first, each once.
fn largest_first(list: &mut Vec<u32>) {
    list.sort_unstable_by(|a, b| b.cmp(a));
    list.dedup();
}

/// Directions, the two nearest merged until there are no more than `most`
/// (9.6.1.3.4.11.1). A merged one lies between the two by how many each stands
/// for, and has the place of the earlier. Of pairs as near the first is taken.
fn merged(
    directions: Vec<[f64; 3]>,
    most: usize,
    budget: &mut Budget,
) -> Result<Vec<[f64; 3]>, Refused> {
    struct Near {
        direction: [f64; 3],
        /// How many it stands for.
        count: f64,
        /// The nearest of those after it, and the cosine between them.
        nearest: usize,
        cosine: f64,
    }
    fn look(all: &mut [Near], from: usize, budget: &mut Budget) -> Result<(), Refused> {
        let Some((one, after)) = all.get_mut(from..).and_then(<[_]>::split_first_mut) else {
            return Ok(());
        };
        budget.step(after.len() as u64)?;
        one.nearest = from + 1;
        one.cosine = f64::NEG_INFINITY;
        for (at, other) in after.iter().enumerate() {
            let cosine = dot(one.direction, other.direction);
            if cosine > one.cosine {
                one.nearest = from + 1 + at;
                one.cosine = cosine;
            }
        }
        Ok(())
    }

    let mut all: Vec<Near> = directions
        .into_iter()
        .map(|direction| Near {
            direction,
            count: 1.0,
            nearest: 0,
            cosine: 0.0,
        })
        .collect();
    if all.len() > most {
        for from in 0..all.len() {
            look(&mut all, from, budget)?;
        }
    }
    while all.len() > most.max(1) {
        budget.step(all.len() as u64)?;
        let mut first = 0;
        let mut second = 1;
        let mut cosine = f64::NEG_INFINITY;
        for (at, one) in all.iter().enumerate().take(all.len() - 1) {
            if one.cosine > cosine {
                (first, second, cosine) = (at, one.nearest, one.cosine);
            }
        }
        let gone = all.remove(second);
        let Some(kept) = all.get_mut(first) else {
            break;
        };
        let share = gone.count / (kept.count + gone.count);
        kept.direction = between(kept.direction, gone.direction, share);
        kept.count += gone.count;
        let direction = kept.direction;
        look(&mut all, first, budget)?;
        for at in 0..all.len() {
            let Some(one) = all.get_mut(at).filter(|_| at != first) else {
                continue;
            };
            if one.nearest == second || one.nearest == first {
                // What it was nearest to is gone or has turned.
                look(&mut all, at, budget)?;
                continue;
            }
            if one.nearest > second {
                one.nearest -= 1;
            }
            if at < first {
                let cosine = dot(one.direction, direction);
                if cosine > one.cosine || cosine == one.cosine && first < one.nearest {
                    one.nearest = first;
                    one.cosine = cosine;
                }
            }
        }
    }
    Ok(all.into_iter().map(|one| one.direction).collect())
}

/// The direction a share of the way from one to another, both of length one,
/// along the great circle through them.
fn between(from: [f64; 3], to: [f64; 3], share: f64) -> [f64; 3] {
    let across = cross(from, to);
    let sine = dot(across, across).sqrt();
    let apart = sine > 1e-12;
    if !apart {
        // They are the same, or opposite and every way leads there, or one of
        // them is no direction.
        return if dot(from, from) > 0.0 { from } else { to };
    }
    let angle = math::atan2(sine, dot(from, to));
    let a = math::sin((1.0 - share) * angle) / sine;
    let b = math::sin(share * angle) / sine;
    [0, 1, 2].map(|axis| from[axis] * a + to[axis] * b)
}

/// A direction as long as one, or nothing where there is none.
fn unit(of: [f64; 3]) -> [f64; 3] {
    let length = dot(of, of).sqrt();
    if length > 0.0 && length.is_finite() {
        of.map(|one| one / length)
    } else {
        [0.0; 3]
    }
}

fn minus(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

#[cfg(test)]
pub(crate) mod tests;
