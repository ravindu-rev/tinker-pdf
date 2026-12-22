//! A view of a scene drawn.
//!
//! What a camera sees is brought onto a picture a corner at a time, cut by the
//! planes nothing beyond is seen of, and laid down as samples, sixteen to a
//! pixel, each of which keeps what is nearest it. A picture is drawn some rows
//! at a time, so that the samples cost memory for those and not for all of it.
//!
//! All of it is in doubles, by the operations IEEE 754 defines to the bit, but
//! for which samples a triangle has, which is in whole numbers. So a picture is
//! the same wherever it is drawn.

use std::sync::Arc;

use crate::budget::Budget;
use crate::clod::Mesh;
use crate::lighting::Surface;
use crate::scene::{product, Name, Refused, Scene, Shape, Sides};
use crate::shown::{Placed, Placement, Shown};

mod cover;
mod cut;
#[cfg(test)]
pub(crate) mod tests;

use cover::{Spot, Triangle, REACH, SAMPLES};
use cut::{cut, settle, Corner, Plane};

/// How many pixels are drawn at once, but for a row wider than that.
const BAND: usize = 1 << 17;

/// The part of the way to the far end of what it sees that a perspective leaves
/// out before the eye, where no near plane is stated. At the eye itself nothing
/// has a picture.
const NEAREST: f64 = 1e-6;

/// A picture to be drawn of a scene.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Shot {
    /// How many pixels wide and high it is.
    pub size: [u32; 2],
    /// Takes a place on the plane of the picture, x to the right of its middle
    /// and y up, to pixels from the picture's upper left corner, to the right and
    /// down: `x a + y c + e` and `x b + y d + f` for `[a, b, c, d, e, f]`.
    pub to_pixels: [f64; 6],
    /// Where the scene is seen from.
    pub viewpoint: Viewpoint,
    /// Whether what is farther is smaller.
    pub perspective: bool,
    /// How wide on the plane of the picture a thing is that is one unit wide,
    /// one unit from the eye in a perspective and at any distance otherwise.
    pub scale: f64,
    /// Nothing nearer to the eye than this is seen. `None` leaves out nothing
    /// before the camera, or in a perspective the first millionth of the way to
    /// the far end of the scene.
    pub near: Option<f64>,
    /// Nothing farther from the eye than this is seen.
    pub far: Option<f64>,
    /// What the scene is drawn over: red, green and blue, from nought to one.
    pub background: [f64; 3],
}

impl Shot {
    /// A picture of so many pixels of what is seen from a place: in perspective,
    /// a right angle wide, on white.
    #[must_use]
    pub fn new(size: [u32; 2], viewpoint: Viewpoint) -> Shot {
        let [width, height] = size.map(f64::from);
        Shot {
            size,
            to_pixels: [1.0, 0.0, 0.0, -1.0, width / 2.0, height / 2.0],
            viewpoint,
            perspective: true,
            scale: width / 2.0,
            near: None,
            far: None,
            background: [1.0; 3],
        }
    }
}

/// Where a scene is seen from: a camera's three axes and its place, in the
/// world.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewpoint {
    right: [f64; 3],
    up: [f64; 3],
    forward: [f64; 3],
    place: [f64; 3],
}

impl Viewpoint {
    /// From a place, looking forward with `up` to the top of the picture.
    ///
    /// `side` is the third axis of the camera, and either way along it may be
    /// the picture's right. The axes of a scene go by the right hand (ECMA-363
    /// 5.4), so the one that is right is the one under which right, up and
    /// forward go by the left: the other would show the scene as in a mirror.
    #[must_use]
    pub fn new(side: [f64; 3], up: [f64; 3], forward: [f64; 3], place: [f64; 3]) -> Viewpoint {
        let mirrored = volume(&side, &up, &forward) > 0.0;
        Viewpoint {
            right: if mirrored {
                side.map(|part| -part)
            } else {
                side
            },
            up,
            forward,
            place,
        }
    }

    /// From where a view node stands: it looks along its third axis backwards,
    /// with the second up.
    #[must_use]
    pub fn of_node(to_world: &[f64; 16]) -> Viewpoint {
        let [x, y, z, place] = columns(to_world);
        Viewpoint::new(x, y, z.map(|part| -part), place)
    }

    /// Takes a place in the world to one before the camera, x to the right, y up
    /// and z away from the eye. A camera without depth, width or height has
    /// none.
    fn world_to_camera(&self) -> Option<[f64; 16]> {
        let volume = volume(&self.right, &self.up, &self.forward);
        let rows = [
            cross(&self.up, &self.forward),
            cross(&self.forward, &self.right),
            cross(&self.right, &self.up),
        ];
        let mut out = [0.0; 16];
        for (row, axis) in rows.iter().enumerate() {
            for column in 0..3 {
                out[column * 4 + row] = axis[column] / volume;
            }
            out[12 + row] = -(dot(axis, &self.place) / volume);
        }
        out[15] = 1.0;
        out.iter().all(|part| part.is_finite()).then_some(out)
    }
}

/// A view of a scene.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Picture {
    /// How many pixels wide and high it is.
    pub size: [u32; 2],
    /// Its pixels, row by row from the top: red, green and blue. All of it is
    /// opaque.
    pub pixels: Vec<[u16; 3]>,
    /// The models that are not in it, or not all of them, by the names of their
    /// nodes, and why.
    pub lost: Vec<(Name, Refused)>,
    /// Whether the scene has more places than [`MAX_INSTANCES`], which are not
    /// in it.
    ///
    /// [`MAX_INSTANCES`]: crate::MAX_INSTANCES
    pub cut: bool,
}

pub(crate) fn dot(a: &[f64; 3], b: &[f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(crate) fn cross(a: &[f64; 3], b: &[f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// The volume three directions span: above nought where they go by the right
/// hand.
fn volume(a: &[f64; 3], b: &[f64; 3], c: &[f64; 3]) -> f64 {
    dot(&cross(a, b), c)
}

/// The three axes of a matrix and where it puts the origin.
pub(crate) fn columns(matrix: &[f64; 16]) -> [[f64; 3]; 4] {
    [0, 4, 8, 12].map(|at| [matrix[at], matrix[at + 1], matrix[at + 2]])
}

/// Where a matrix puts a place.
pub(crate) fn moved(matrix: &[f64; 16], at: &[f64; 3]) -> [f64; 3] {
    let row = |row: usize| {
        let turned = matrix[row] * at[0] + matrix[4 + row] * at[1] + matrix[8 + row] * at[2];
        turned + matrix[12 + row]
    };
    [row(0), row(1), row(2)]
}

/// The corners of a box, by its least and its greatest.
fn corners(bounds: &[[f64; 3]; 2]) -> [[f64; 3]; 8] {
    std::array::from_fn(|corner| std::array::from_fn(|axis| bounds[corner >> axis & 1][axis]))
}

/// The box round the positions of a mesh, along its own axes. A mesh without a
/// position has none.
fn bounds(mesh: &Mesh) -> Option<[[f64; 3]; 2]> {
    let mut found: Option<[[f64; 3]; 2]> = None;
    for position in &mesh.positions {
        let at = position.map(f64::from);
        if !at.iter().all(|part| part.is_finite()) {
            continue;
        }
        let [least, most] = found.get_or_insert([at; 2]);
        for axis in 0..3 {
            least[axis] = least[axis].min(at[axis]);
            most[axis] = most[axis].max(at[axis]);
        }
    }
    found
}

/// What a shot comes down to for a place before the camera.
#[derive(Clone, Debug)]
struct Stage {
    perspective: bool,
    scale: f64,
    to_pixels: [f64; 6],
    /// What is seen lies on the side of each that is kept.
    planes: Vec<Plane>,
}

/// Beyond more planes than there are bits, the last of these stands for all
/// that have none of their own.
const LAST_PLANE: usize = 62;
/// A place that is none, since its numbers are not finite.
const NOWHERE: u64 = 1 << 63;

impl Stage {
    /// `far_end` is how far from the eye the farthest of the scene is.
    fn new(shot: &Shot, far_end: f64) -> Stage {
        let near = match shot.near {
            Some(near) if near > 0.0 || !shot.perspective => near.max(0.0),
            _ if shot.perspective => far_end * NEAREST,
            _ => 0.0,
        };
        let mut planes = vec![Plane {
            normal: [0.0, 0.0, 1.0],
            offset: -near,
        }];
        planes.extend(shot.far.map(|far| Plane {
            normal: [0.0, 0.0, -1.0],
            offset: far,
        }));
        // The sides of a band round the picture. A pixel is so much of x and of
        // y, and so much on its own, which in a perspective goes by z.
        let [a, b, c, d, e, f] = shot.to_pixels;
        for [x, y, own] in [[a, c, e], [b, d, f]] {
            for sign in [1.0, -1.0] {
                let rest = sign * own + REACH;
                let [z, offset] = if shot.perspective {
                    [rest, 0.0]
                } else {
                    [0.0, rest]
                };
                let turn = sign * shot.scale;
                planes.push(Plane {
                    normal: [turn * x, turn * y, z],
                    offset,
                });
            }
        }
        Stage {
            perspective: shot.perspective,
            scale: shot.scale,
            to_pixels: shot.to_pixels,
            planes,
        }
    }

    /// Where a place that lies beyond none of the planes is on the picture.
    fn spot(&self, at: &[f64; 3]) -> Spot {
        let (over, near) = if self.perspective {
            (1.0 / at[2], 1.0 / at[2])
        } else {
            (1.0, -at[2])
        };
        let [x, y] = [at[0], at[1]].map(|part| part * self.scale * over);
        let [a, b, c, d, e, f] = self.to_pixels;
        Spot::new([x * a + y * c + e, x * b + y * d + f], near)
    }

    /// The planes a place lies beyond, a bit for each.
    fn beyond(&self, at: &[f64; 3]) -> u64 {
        if !at.iter().all(|part| part.is_finite()) {
            return NOWHERE;
        }
        let mut beyond = 0;
        for (which, plane) in self.planes.iter().enumerate() {
            let kept = plane.of(at) >= 0.0;
            if !kept {
                beyond |= 1 << which.min(LAST_PLANE);
            }
        }
        beyond
    }

    /// Whether a face is seen from its front, where its corners go round
    /// against the clock. One that is seen from its edge has no side.
    fn front(&self, face: &[[f64; 3]; 3]) -> Option<bool> {
        let [a, b, c] = face;
        let round = if self.perspective {
            // What the three span from the eye. They go round as they lie on
            // the picture, wherever before or behind the eye they are.
            dot(&cross(a, b), c)
        } else {
            (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
        };
        (round != 0.0).then_some(round > 0.0)
    }
}

/// A position of a mesh, before the camera and on the picture.
#[derive(Clone, Copy, Debug)]
struct Seen {
    at: [f64; 3],
    /// The planes it lies beyond. It has a spot where there are none.
    beyond: u64,
    spot: Spot,
}

/// A model where it stands, to be drawn.
struct Item<'s> {
    shown: Shown<'s>,
    mesh: Arc<Mesh>,
    to_camera: [f64; 16],
    /// The rows of the picture it can be in.
    rows: [i64; 2],
    /// What draws each of its parts.
    surfaces: Vec<Surface>,
}

/// One of the triangles a face comes down to.
struct Piece {
    face: usize,
    triangle: Triangle,
    shares: Shares,
}

/// How much of each corner of a face there is in each corner of a triangle of
/// it.
#[derive(Clone, Copy, Debug)]
enum Shares {
    /// The triangle is the face, and its corners are these of the face's.
    Whole([u8; 3]),
    Cut([[f64; 3]; 3]),
}

impl Item<'_> {
    /// Where its positions are, before the camera and on the picture.
    fn seen(&self, stage: &Stage, into: &mut Vec<Seen>) {
        into.clear();
        into.extend(self.mesh.positions.iter().map(|position| {
            let at = moved(&self.to_camera, &position.map(f64::from));
            let beyond = stage.beyond(&at);
            let spot = if beyond == 0 {
                stage.spot(&at)
            } else {
                Spot::default()
            };
            Seen { at, beyond, spot }
        }));
    }

    /// Goes over the triangles it shows of its faces, one face after another.
    fn pieces(
        &self,
        stage: &Stage,
        seen: &[Seen],
        mut each: impl FnMut(Piece) -> Result<(), Refused>,
    ) -> Result<(), Refused> {
        let (mut left, mut room) = (Vec::new(), Vec::new());
        for face in 0..self.mesh.len() {
            let at = |corner: usize| {
                let corner = self.mesh.corner(face, corner)?;
                seen.get(corner.position as usize)
            };
            let (Some(a), Some(b), Some(c)) = (at(0), at(1), at(2)) else {
                continue;
            };
            let corners = [a, b, c];
            let any = a.beyond | b.beyond | c.beyond;
            // The planes that have none in common say nothing here.
            let all = a.beyond & b.beyond & c.beyond & !(1 << LAST_PLANE);
            if any & NOWHERE != 0 || all != 0 {
                continue;
            }
            let Some(front) = stage.front(&corners.map(|corner| corner.at)) else {
                continue;
            };
            if !self.shown.sides.shows(front) {
                continue;
            }
            if any == 0 {
                if let Some((triangle, order)) = Triangle::new(corners.map(|corner| corner.spot)) {
                    each(Piece {
                        face,
                        triangle,
                        shares: Shares::Whole(order),
                    })?;
                }
                continue;
            }
            left.clear();
            left.extend(corners.iter().enumerate().map(|(which, corner)| Corner {
                at: corner.at,
                share: std::array::from_fn(|own| if own == which { 1.0 } else { 0.0 }),
            }));
            for (which, plane) in stage.planes.iter().enumerate() {
                if any >> which.min(LAST_PLANE) & 1 == 1 {
                    cut(&mut left, plane, &mut room);
                }
            }
            settle(&mut left);
            let Some((first, rest)) = left.split_first() else {
                continue;
            };
            for pair in rest.windows(2) {
                let corners = [first, &pair[0], &pair[1]];
                let Some((triangle, order)) =
                    Triangle::new(corners.map(|corner| stage.spot(&corner.at)))
                else {
                    continue;
                };
                each(Piece {
                    face,
                    triangle,
                    shares: Shares::Cut(order.map(|which| corners[usize::from(which)].share)),
                })?;
            }
        }
        Ok(())
    }
}

impl Sides {
    /// Whether a face is drawn that is seen from its front, or from its back.
    fn shows(self, front: bool) -> bool {
        match self {
            Sides::Neither => false,
            Sides::Front => front,
            Sides::Back => !front,
            Sides::Both => true,
        }
    }
}

/// Some rows of a picture as they are drawn.
struct Band {
    rows: [i64; 2],
    width: i64,
    /// How near what each sample shows is.
    near: Vec<f64>,
    /// What that is, by its place in `kept`, or [`NOTHING`].
    what: Vec<u32>,
    kept: Vec<Kept>,
    cuts: Vec<[[f64; 3]; 3]>,
}

const NOTHING: u32 = u32::MAX;

/// A triangle that some sample shows, or has shown.
#[derive(Clone, Copy)]
struct Kept {
    triangle: Triangle,
    item: u32,
    face: u32,
    shares: KeptShares,
}

/// [`Shares`], those of a cut face by their place in the band's.
#[derive(Clone, Copy)]
enum KeptShares {
    Whole([u8; 3]),
    Cut(u32),
}

impl KeptShares {
    /// How much of each corner of the face there is in a place, by how much of
    /// each of the triangle's there is.
    fn of(&self, share: &[f64; 3], cuts: &[[[f64; 3]; 3]]) -> [f64; 3] {
        let mut out = [0.0; 3];
        match self {
            KeptShares::Whole(which) => {
                for (corner, share) in which.iter().zip(share) {
                    out[usize::from(*corner % 3)] = *share;
                }
            }
            KeptShares::Cut(at) => {
                let corners = cuts.get(*at as usize).copied().unwrap_or_default();
                for (corner, share) in corners.iter().zip(share) {
                    for (out, own) in out.iter_mut().zip(corner) {
                        *out += own * share;
                    }
                }
            }
        }
        out
    }
}

impl Band {
    /// Begins some rows with nothing in them.
    fn begin(&mut self, rows: [i64; 2]) {
        let samples = ((rows[1] - rows[0]) * self.width) as usize * SAMPLES;
        self.rows = rows;
        self.near.clear();
        self.near.resize(samples, f64::NEG_INFINITY);
        self.what.clear();
        self.what.resize(samples, NOTHING);
        self.kept.clear();
        self.cuts.clear();
    }

    /// The first sample of a pixel.
    fn first(&self, column: i64, row: i64) -> usize {
        ((row - self.rows[0]) * self.width + column) as usize * SAMPLES
    }

    /// Lays down a triangle of the item that stands at `item`: every sample it
    /// is nearer at shows it from now on.
    fn lay(&mut self, item: usize, piece: &Piece, budget: &mut Budget) -> Result<(), Refused> {
        let edges = piece.triangle.edges();
        let [first, last] = piece.triangle.rows();
        let rows = first.max(self.rows[0])..(last + 1).min(self.rows[1]);
        let mut own = None;
        budget.sample(1)?;
        for row in rows {
            let [from, to] = edges.span(row, [0, self.width]);
            budget.sample(1 + (to - from) as u64 * SAMPLES as u64)?;
            for column in from..to {
                let covered = edges.covered(column, row);
                let place = self.first(column, row);
                for sample in 0..SAMPLES {
                    if covered.mask >> sample & 1 == 0 {
                        continue;
                    }
                    let near = edges.near(&covered, sample);
                    let Some(nearest) = self.near.get_mut(place + sample) else {
                        continue;
                    };
                    if near <= *nearest || near.is_nan() {
                        continue;
                    }
                    *nearest = near;
                    let what = match own {
                        Some(own) => own,
                        None => {
                            *own.insert(keep(&mut self.kept, &mut self.cuts, item, piece, budget)?)
                        }
                    };
                    self.what[place + sample] = what;
                }
            }
        }
        Ok(())
    }
}

/// Keeps a triangle, and says where.
fn keep(
    kept: &mut Vec<Kept>,
    cuts: &mut Vec<[[f64; 3]; 3]>,
    item: usize,
    piece: &Piece,
    budget: &mut Budget,
) -> Result<u32, Refused> {
    let shares = match &piece.shares {
        Shares::Whole(which) => KeptShares::Whole(*which),
        Shares::Cut(corners) => {
            budget.keep::<[[f64; 3]; 3]>()?;
            cuts.push(*corners);
            KeptShares::Cut(cuts.len() as u32 - 1)
        }
    };
    budget.keep::<Kept>()?;
    kept.push(Kept {
        triangle: piece.triangle,
        item: item as u32,
        face: piece.face as u32,
        shares,
    });
    Ok(kept.len() as u32 - 1)
}

/// How many pixels wide and high a picture may be.
const MAX_SIDE: u32 = 1 << 16;

/// A part of a colour as a pixel has it.
fn sixteen(part: f64) -> u16 {
    (part.clamp(0.0, 1.0) * f64::from(u16::MAX)).round() as u16
}

/// A reason that is not one model's: the picture's budget is spent.
fn spent(why: Refused) -> Result<(), Refused> {
    match why {
        Refused::TooLarge | Refused::TooLong => Err(why),
        Refused::CutOff | Refused::Broken => Ok(()),
    }
}

impl Scene<'_> {
    /// Draws a view of the scene.
    ///
    /// The budget is for all of it, the meshes and the picture. One that does
    /// not go round refuses the picture, since one that a model is missing from
    /// for that is not the scene's. A model whose data are broken is
    /// left out, and [`Picture::lost`] names it.
    pub fn draw(&self, shot: &Shot, budget: &mut Budget) -> Result<Picture, Refused> {
        self.draw_by(shot, BAND, budget)
    }

    /// [`Scene::draw`], so many pixels at once.
    fn draw_by(&self, shot: &Shot, band: usize, budget: &mut Budget) -> Result<Picture, Refused> {
        let before = budget.bytes();
        let drawn = self.drawn(shot, band, budget);
        let held = drawn
            .as_ref()
            .map_or(0, |drawn| size_of_val(&drawn.pixels[..]));
        budget.settle(before, held as u64);
        drawn
    }

    fn drawn(&self, shot: &Shot, band: usize, budget: &mut Budget) -> Result<Picture, Refused> {
        let [width, height] = shot.size;
        if width.max(height) > MAX_SIDE {
            return Err(Refused::TooLarge);
        }
        let pixels = u64::from(width) * u64::from(height);
        budget.hold(pixels * size_of::<[u16; 3]>() as u64)?;
        let mut picture = Picture {
            size: shot.size,
            pixels: vec![shot.background.map(sixteen); pixels as usize],
            lost: Vec::new(),
            cut: false,
        };
        let Some((stage, items)) = self.staged(shot, &mut picture, budget)? else {
            return Ok(picture);
        };

        let [width, height] = [width, height].map(i64::from);
        let rows = (band as i64 / width.max(1)).clamp(1, height.max(1));
        let samples = rows as u64 * width as u64 * SAMPLES as u64;
        budget.hold(samples * (size_of::<f64>() + size_of::<u32>()) as u64)?;
        let most = items.iter().map(|item| item.mesh.positions.len()).max();
        budget.hold((most.unwrap_or(0) * size_of::<Seen>()) as u64)?;
        let mut band = Band {
            rows: [0; 2],
            width,
            near: Vec::new(),
            what: Vec::new(),
            kept: Vec::new(),
            cuts: Vec::new(),
        };
        let mut seen = Vec::new();
        let before = budget.bytes();
        let bands = picture.pixels.chunks_mut((rows * width).max(1) as usize);
        for (top, out) in (0..).step_by(rows as usize).zip(bands) {
            let bottom = (top + rows).min(height);
            budget.sample(out.len() as u64 * SAMPLES as u64)?;
            band.begin([top, bottom]);
            for (which, item) in items.iter().enumerate() {
                if item.rows[0] >= bottom || item.rows[1] <= top {
                    continue;
                }
                let corners = item.mesh.positions.len() + item.mesh.len();
                budget.sample(corners as u64)?;
                item.seen(&stage, &mut seen);
                item.pieces(&stage, &seen, |piece| band.lay(which, &piece, budget))?;
            }
            band.show(&stage, &items, &shot.background, out);
            budget.settle(before, 0);
        }
        Ok(picture)
    }

    /// The models of the scene as a shot has them, or nothing where nothing of
    /// it is before the camera. What `picture` lacks of the scene is said there.
    fn staged<'s>(
        &'s self,
        shot: &Shot,
        picture: &mut Picture,
        budget: &mut Budget,
    ) -> Result<Option<(Stage, Vec<Item<'s>>)>, Refused> {
        let Some(from_world) = shot.viewpoint.world_to_camera() else {
            return Ok(None);
        };
        let Placement { models, cut } = self.placed(budget);
        picture.cut = cut;
        let height = i64::from(shot.size[1]);
        let mut items = Vec::new();
        let mut boxes = Vec::new();
        let mut far_end = 0.0f64;
        for placed in models {
            let Placed {
                node,
                shown,
                to_world,
                mesh,
            } = placed;
            if let Some(why) = mesh
                .as_ref()
                .map_or_else(|why| Some(*why), |mesh| mesh.stopped)
            {
                spent(why)?;
                picture.lost.push((node.clone(), why));
            }
            let Some(mesh) = mesh.ok().filter(|mesh| mesh.shape == Shape::Mesh) else {
                continue;
            };
            budget.sample(mesh.positions.len() as u64)?;
            let Some(bounds) = bounds(&mesh) else {
                continue;
            };
            let to_camera = product(&from_world, &to_world);
            let ends = corners(&bounds).map(|corner| moved(&to_camera, &corner));
            far_end = ends.iter().fold(far_end, |far, end| far.max(end[2]));
            boxes.push(ends);
            items.push(Item {
                surfaces: Surface::of_parts(self, &shown),
                shown,
                mesh,
                to_camera,
                rows: [0; 2],
            });
        }
        if far_end <= 0.0 {
            return Ok(None);
        }
        let stage = Stage::new(shot, far_end);
        for (item, ends) in items.iter_mut().zip(&boxes) {
            item.rows = stage.rows(ends, height);
        }
        Ok(Some((stage, items)))
    }
}

impl Stage {
    /// The rows of a picture so high that something may be in, by the corners of
    /// a box round it.
    fn rows(&self, ends: &[[f64; 3]; 8], height: i64) -> [i64; 2] {
        let whole = [0, height];
        let before = self.planes.first();
        if !before.is_some_and(|near| ends.iter().all(|end| near.of(end) >= 0.0)) {
            return whole;
        }
        let downs = ends.map(|end| {
            let over = if self.perspective { 1.0 / end[2] } else { 1.0 };
            let [_, b, _, d, _, f] = self.to_pixels;
            (end[0] * b + end[1] * d) * self.scale * over + f
        });
        if !downs.iter().all(|down| down.is_finite()) {
            return whole;
        }
        // A row more either way, for the rounding of a corner's place.
        let least = downs.iter().copied().fold(f64::INFINITY, f64::min);
        let most = downs.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let row = |down: f64| (down.floor() as i64).clamp(0, height);
        [row(least - 1.0), row(most + 2.0)]
    }
}

impl Band {
    /// Puts what its samples show into the pixels of its rows.
    fn show(&self, stage: &Stage, items: &[Item<'_>], ground: &[f64; 3], out: &mut [[u16; 3]]) {
        let mut known: Vec<(u32, [f64; 3])> = Vec::with_capacity(SAMPLES);
        for (pixel, (out, what)) in out.iter_mut().zip(self.what.chunks(SAMPLES)).enumerate() {
            if what.iter().all(|what| *what == NOTHING) {
                continue;
            }
            let column = pixel as i64 % self.width;
            let row = self.rows[0] + pixel as i64 / self.width;
            known.clear();
            let mut sum = [0.0; 3];
            for what in what {
                let colour = match known.iter().find(|(of, _)| of == what) {
                    Some((_, colour)) => *colour,
                    None => {
                        let colour = self.colour(stage, items, *what, column, row);
                        let colour = colour.unwrap_or(*ground);
                        known.push((*what, colour));
                        colour
                    }
                };
                for (sum, part) in sum.iter_mut().zip(&colour) {
                    *sum += part;
                }
            }
            *out = sum.map(|sum| sixteen(sum / SAMPLES as f64));
        }
    }

    /// The colour of a triangle in a pixel, in the middle of the samples it has
    /// there.
    fn colour(
        &self,
        stage: &Stage,
        items: &[Item<'_>],
        what: u32,
        column: i64,
        row: i64,
    ) -> Option<[f64; 3]> {
        let kept = self.kept.get(what as usize)?;
        let item = items.get(kept.item as usize)?;
        let face = kept.face as usize;
        let surface = item.surfaces.get(item.mesh.part(face)? as usize)?;

        // What there is of each corner on the picture, and in the world: a
        // nearer one has more.
        let edges = kept.triangle.edges();
        let mut shares = edges.middle(&edges.covered(column, row));
        if stage.perspective {
            for (share, spot) in shares.iter_mut().zip(&kept.triangle.spots) {
                *share *= spot.near;
            }
        }
        let all = shares[0] + shares[1] + shares[2];
        let shares = kept.shares.of(&shares.map(|share| share / all), &self.cuts);
        Some(surface.colour(&item.mesh, face, &shares))
    }
}
