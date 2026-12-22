//! A view of a scene drawn.
//!
//! What a camera sees is brought onto a picture a corner at a time, cut by the
//! planes nothing beyond is seen of, and laid down as samples, sixteen to a
//! pixel, each of which keeps what is nearest it. A picture is drawn some rows
//! at a time, so that the samples cost memory for those and not for all of it.
//! Which faces, edges and vertices of a model there are to be laid is its render
//! mode's to say, and is found here before any row is drawn.
//!
//! All of it is in doubles, by the operations IEEE 754 defines to the bit, but
//! for which samples a triangle has, which is in whole numbers. So a picture is
//! the same wherever it is drawn.

use std::collections::BTreeMap;
use std::sync::Arc;

use tinker_pdf_math::{cos, to_radians};

use crate::budget::Budget;
use crate::clod::Mesh;
use crate::facet::{cofactors, from_to, Eye, Facet};
use crate::lighting::{LightingScheme, Setting};
use crate::mode::{Edges, Ink, Plan, RenderMode, RenderStyle};
use crate::pose::{stances, NodeOverride, Stance};
use crate::scene::{product, Instance, Name, Part, Refused, Scene, Shape, Sides, View};
use crate::shown::Placed;
use crate::surface::{Paints, Shaders, Surface};

mod band;
mod cover;
mod cut;
mod marks;
mod section;
mod stroke;
#[cfg(test)]
pub(crate) mod tests;

use band::Band;
use cover::{Spot, Triangle, PARTS, REACH};
use cut::{cut, met, settle, Corner, Plane};
use marks::{edges, elements, places, vertices, Mark, Side};
pub use section::Section;

/// How many pixels are drawn at once, but for a row wider than that.
const BAND: usize = 1 << 17;

/// The part of the way to the far end of what it sees that a perspective leaves
/// out before the eye, where no near plane is stated. At the eye itself nothing
/// has a picture.
const NEAREST: f64 = 1e-6;

/// How wide a line is on the plane of the picture, and how many pixels it has at
/// least and at most.
const LINE_WIDTH: f64 = 0.75;
const LINE_PIXELS: [f64; 2] = [1.0, 256.0];

/// How many degrees short of the angle asked for an edge may fold and still be
/// an outline: the file's numbers are rounded, and an edge is often folded by
/// just that angle.
const CREASE_ROUNDING: f64 = 1.0 / 64.0;

/// How far beyond a section something may lie and still be in its plane, as a
/// part of how wide the box round the scene and the world's origin is: more than
/// what a file's single precision does to a face that lies in it, and less than a
/// picture shows.
const LEEWAY: f64 = 1.0 / 2_097_152.0;

/// How far out of its plane the square of a section is, in pixels: before what
/// lies in it for those who look into what is cut open, and behind that for all
/// others. The corners of two faces in one plane, each rounded to half a 256th of
/// a pixel either way, set one before the other by less.
const LIFTED: f64 = 1.0 / 128.0;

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
    /// What is drawn of it. A line is three quarters of a unit of the picture's
    /// plane wide, and no less than a pixel, and a vertex is a dot twice as
    /// wide.
    pub mode: RenderMode,
    /// What lights it.
    pub lighting: LightingScheme,
    /// What a view of the artwork's own is shown of it: its passes and its fog.
    /// `None` draws all of the scene once, whichever passes its shaders are for,
    /// and without fog.
    pub view: Option<View>,
    /// The planes it is cut open by.
    pub sections: Vec<Section>,
    /// What is made of some of its nodes, in place of what the scene has.
    pub nodes: Vec<NodeOverride>,
}

impl Shot {
    /// A picture of so many pixels of what is seen from a place: in perspective,
    /// a right angle wide, solid, in the artwork's own light, on white.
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
            mode: RenderMode::new(RenderStyle::Solid),
            lighting: LightingScheme::Artwork,
            view: None,
            sections: Vec::new(),
            nodes: Vec::new(),
        }
    }

    /// How many pixels long a unit of the plane of the picture is, whichever way
    /// it lies.
    fn pixels(&self) -> f64 {
        let [a, b, c, d, _, _] = self.to_pixels;
        (a * d - b * c).abs().sqrt()
    }
}

/// Where a scene is seen from: a camera's three axes and its place, in the
/// world.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewpoint {
    pub(crate) right: [f64; 3],
    pub(crate) up: [f64; 3],
    pub(crate) forward: [f64; 3],
    pub(crate) place: [f64; 3],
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
        inverse(&[self.right, self.up, self.forward, self.place])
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
    /// The textures that are not on what is in it, by their names, and why.
    pub bare: Vec<(Name, Refused)>,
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

/// The matrix that takes back what one of these axes does that puts the origin
/// at this place. Axes that span no volume have none.
pub(crate) fn inverse([x, y, z, place]: &[[f64; 3]; 4]) -> Option<[f64; 16]> {
    let volume = volume(x, y, z);
    let mut out = [0.0; 16];
    for (row, axis) in [cross(y, z), cross(z, x), cross(x, y)].iter().enumerate() {
        for column in 0..3 {
            out[column * 4 + row] = axis[column] / volume;
        }
        out[12 + row] = -(dot(axis, place) / volume);
    }
    out[15] = 1.0;
    out.iter().all(|part| part.is_finite()).then_some(out)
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

/// The box round some places. One that is nowhere is left out of it.
fn around(places: impl IntoIterator<Item = [f64; 3]>) -> Option<[[f64; 3]; 2]> {
    let mut places = places
        .into_iter()
        .filter(|at| at.iter().all(|part| part.is_finite()));
    let first = places.next()?;
    Some(places.fold([first; 2], |[least, most], at| {
        [
            std::array::from_fn(|axis| least[axis].min(at[axis])),
            std::array::from_fn(|axis| most[axis].max(at[axis])),
        ]
    }))
}

/// How wide the box round some places is, from its least corner to its greatest,
/// or nought where that is no number.
fn wide(places: impl IntoIterator<Item = [f64; 3]>) -> f64 {
    let across = around(places).map(|[least, most]| from_to(&least, &most));
    let wide = across.map_or(0.0, |across| dot(&across, &across).sqrt());
    if wide.is_finite() {
        wide
    } else {
        0.0
    }
}

/// What a shot comes down to for a place before the camera.
#[derive(Clone, Debug)]
struct Stage {
    perspective: bool,
    scale: f64,
    to_pixels: [f64; 6],
    /// How many pixels wide a thing one unit wide is, one unit from the eye.
    pixels: f64,
    /// What is seen lies on the side of each that is kept.
    planes: Vec<Plane>,
    /// How many of them are the picture's own. The sections' come after those,
    /// each so far out of its place that what lies in it is kept.
    own: usize,
    leeway: f64,
}

/// Beyond more planes than there are bits, the last of these stands for all
/// that have none of their own.
const LAST_PLANE: usize = 62;
/// A place that is none, since its numbers are not finite.
const NOWHERE: u64 = 1 << 63;

impl Stage {
    /// `far_end` is how far from the eye the farthest of the scene is, and
    /// `leeway` how far beyond a section what lies in its plane may be.
    fn new(shot: &Shot, far_end: f64, leeway: f64) -> Stage {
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
        let own = planes.len();
        let sections = shot.sections.iter();
        planes.extend(sections.map(|section| section.plane(&shot.viewpoint, leeway)));
        Stage {
            perspective: shot.perspective,
            scale: shot.scale,
            to_pixels: shot.to_pixels,
            pixels: shot.scale.abs() * shot.pixels(),
            planes,
            own,
            leeway,
        }
    }

    /// How many samples it takes to hold something to the planes: one, and one
    /// more for each section.
    fn cost(&self) -> u64 {
        1 + (self.planes.len() - self.own) as u64
    }

    /// How wide a pixel is, so far from the eye.
    fn pixel(&self, far: f64) -> f64 {
        if self.perspective {
            far / self.pixels
        } else {
            1.0 / self.pixels
        }
    }

    /// How much nearer than a place so near something is that lies a pixel's
    /// width before it, in the numbers a [`Spot`] has.
    fn slack(&self, near: f64) -> f64 {
        if self.perspective {
            // At the distance z a pixel is z over `pixels` wide, and a step from
            // there changes one over z by that step over the square of z.
            near / self.pixels
        } else {
            1.0 / self.pixels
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

    /// A place before the camera, held to the first of the planes, so many.
    fn seen(&self, at: [f64; 3], planes: usize) -> Seen {
        let beyond = self.beyond(&at, planes);
        let spot = (beyond == 0).then(|| self.spot(&at));
        Seen {
            at,
            beyond,
            spot: spot.unwrap_or_default(),
        }
    }

    /// Which of so many planes a place lies beyond, a bit for each.
    fn beyond(&self, at: &[f64; 3], planes: usize) -> u64 {
        if !at.iter().all(|part| part.is_finite()) {
            return NOWHERE;
        }
        let mut beyond = 0;
        for (which, plane) in self.planes.iter().enumerate().take(planes) {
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

    /// What of a line lies beyond none of so many planes: from which share of the
    /// way between its ends to which.
    fn within(&self, ends: [&[f64; 3]; 2], planes: usize) -> Option<[f64; 2]> {
        let [mut first, mut last] = [0.0f64, 1.0f64];
        for plane in self.planes.iter().take(planes) {
            let [from, to] = ends.map(|end| plane.of(end));
            match (from >= 0.0, to >= 0.0) {
                (true, true) => {}
                (true, false) => last = last.min(from / (from - to)),
                (false, true) => first = first.max(from / (from - to)),
                (false, false) => return None,
            }
        }
        (first <= last).then_some([first, last])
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

/// A model where it stands, or its box, to be drawn; or what shows a section.
struct Item<'s> {
    mesh: Arc<Mesh>,
    /// What the corners of each of its parts have.
    parts: &'s [Part],
    /// Takes a place of the mesh's to the world, and these a normal of it.
    to_world: [f64; 16],
    cofactors: [[f64; 3]; 3],
    /// Which sides of its faces are drawn.
    sides: Sides,
    /// How many of the stage's planes it is cut by.
    planes: usize,
    /// Its positions.
    seen: Vec<Seen>,
    /// The rows of the picture it can be in, without the width of its lines.
    rows: [i64; 2],
    /// What draws the faces of each part, or nothing where no part's are.
    faces: Vec<Option<Surface>>,
    /// Its lines and its dots, what draws those of each part, and half of how
    /// wide they are, in parts of a pixel.
    marks: Vec<Mark>,
    inks: Vec<Option<Surface>>,
    half: i64,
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
    /// Whether it can be in some of these rows, or in so many above or below
    /// them.
    fn meets(&self, rows: [i64; 2], round: i64) -> bool {
        self.rows[0] < rows[1] + round && self.rows[1] > rows[0] - round
    }

    /// The corners of a face, before the camera.
    fn corners(&self, face: usize) -> Option<[&Seen; 3]> {
        let at = |corner: usize| {
            let corner = self.mesh.corner(face, corner)?;
            self.seen.get(corner.position as usize)
        };
        Some([at(0)?, at(1)?, at(2)?])
    }

    /// Whether anything is drawn of a face, a line or a point of it.
    fn draws(&self, element: usize) -> bool {
        let part = self.mesh.part(element).unwrap_or(0) as usize;
        let mut inks = [&self.faces, &self.inks].into_iter();
        inks.any(|of| of.get(part).is_some_and(Option::is_some))
    }

    /// Where a plane that is so far out of its place meets a face, a line or a
    /// point of it.
    fn met(&self, element: usize, plane: &Plane, out: f64) -> Option<[[f64; 3]; 2]> {
        let mut corners = [[0.0; 3]; 3];
        let count = self.mesh.corners();
        for (which, at) in corners.iter_mut().enumerate().take(count) {
            let corner = self.mesh.corner(element, which)?;
            let seen = self.seen.get(corner.position as usize)?;
            if seen.beyond & NOWHERE != 0 {
                return None;
            }
            *at = seen.at;
        }
        met(corners.get(..count)?, plane, out)
    }

    /// Whether the side of a face is drawn that is seen.
    fn shows(&self, stage: &Stage, face: usize) -> bool {
        let part = self.mesh.part(face).unwrap_or(0) as usize;
        let drawn = self.faces.get(part).is_some_and(Option::is_some);
        let corners = self.corners(face).filter(|_| drawn);
        let front = corners.and_then(|corners| stage.front(&corners.map(|corner| corner.at)));
        front.is_some_and(|front| self.sides.shows(front))
    }

    /// Goes over the triangles it shows of its faces, one face after another.
    fn pieces(
        &self,
        stage: &Stage,
        mut each: impl FnMut(Piece) -> Result<(), Refused>,
    ) -> Result<(), Refused> {
        let (mut left, mut room) = (Vec::new(), Vec::new());
        for face in 0..self.mesh.len() {
            let Some(corners) = self.corners(face) else {
                continue;
            };
            let [a, b, c] = corners.map(|corner| corner.beyond);
            let any = a | b | c;
            // The planes that have none in common say nothing here.
            let all = a & b & c & !(1 << LAST_PLANE);
            if any & NOWHERE != 0 || all != 0 {
                continue;
            }
            let Some(front) = stage.front(&corners.map(|corner| corner.at)) else {
                continue;
            };
            if !self.sides.shows(front) {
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
            for (which, plane) in stage.planes.iter().enumerate().take(self.planes) {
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

    /// The ends of a line of it on the picture, and how much of the mark's second
    /// end there is in each: nought and one, but where the line is cut.
    fn line(&self, stage: &Stage, mark: &Mark) -> Option<([Spot; 2], [f64; 2])> {
        let end = |end: u8| {
            let corner = self.mesh.corner(mark.element as usize, usize::from(end))?;
            self.seen.get(corner.position as usize)
        };
        let ends = [end(mark.ends[0])?, end(mark.ends[1])?];
        let [from, to] = ends;
        if (from.beyond | to.beyond) & NOWHERE != 0 {
            return None;
        }
        if from.beyond | to.beyond == 0 {
            return Some((ends.map(|end| end.spot), [0.0, 1.0]));
        }
        let along = stage.within(ends.map(|end| &end.at), self.planes)?;
        let spot = |share: f64| {
            let part = |axis: usize| from.at[axis] + (to.at[axis] - from.at[axis]) * share;
            stage.spot(&[part(0), part(1), part(2)])
        };
        Some((along.map(spot), along))
    }

    /// What draws a line of it.
    fn ink(&self, mark: &Mark) -> Option<&Surface> {
        let part = self.mesh.part(mark.element as usize)?;
        self.inks.get(part as usize)?.as_ref()
    }

    /// Whether something behind a line of it is seen through that.
    fn mark_seen_through(&self, mark: &Mark) -> bool {
        self.ink(mark).is_some_and(Surface::seen_through)
    }

    /// One of its faces, lines or points as it stands in the world.
    fn facet(&self, element: usize, eye: &Eye) -> Facet<'_> {
        let part = self.mesh.part(element);
        let part = part.and_then(|part| self.parts.get(part as usize));
        let layers = part.map_or(&[][..], |part| &part.layers);
        Facet::new(
            &self.mesh,
            element,
            &self.to_world,
            &self.cofactors,
            layers,
            eye,
        )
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

/// How many pixels wide and high a picture may be.
const MAX_SIDE: u32 = 1 << 16;

/// A part of a colour as a pixel has it.
fn sixteen(part: f64) -> u16 {
    (part.clamp(0.0, 1.0) * f64::from(u16::MAX)).round() as u16
}

impl Scene<'_> {
    /// Draws a view of the scene.
    ///
    /// The budget is for all of it, the meshes, the textures and the picture. One
    /// that does not go round refuses the picture, since one that a model is
    /// missing from for that is not the scene's. A model whose data are broken is
    /// left out, and [`Picture::lost`] names it, and [`Picture::bare`] names a
    /// texture that is.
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
            bare: Vec::new(),
            cut: false,
        };
        let Some(staged) = self.staged(shot, &mut picture, budget)? else {
            return Ok(picture);
        };

        let [width, height] = [width, height].map(i64::from);
        let rows = (band as i64 / width.max(1)).clamp(1, height.max(1));
        budget.hold(Band::samples((rows * width) as u64))?;
        let mut band = Band::new(&staged, shot.background, width);
        let bands = picture.pixels.chunks_mut((rows * width).max(1) as usize);
        for (top, out) in (0..).step_by(rows as usize).zip(bands) {
            band.draw([top, (top + rows).min(height)], out, budget)?;
        }
        Ok(picture)
    }

    /// The models of the scene as a shot has them, or nothing where nothing of
    /// it is before the camera. What `picture` lacks of the scene is said there.
    fn staged(
        &self,
        shot: &Shot,
        picture: &mut Picture,
        budget: &mut Budget,
    ) -> Result<Option<Staged<'_>>, Refused> {
        let Some(from_world) = shot.viewpoint.world_to_camera() else {
            return Ok(None);
        };
        let instances = self.posed(&shot.nodes);
        picture.cut = instances.cut;
        let places = &instances.places;
        let stances = stances(&shot.nodes, places);
        let hidden = |at: usize| stances.get(at).is_some_and(Stance::hidden);
        let passes = shot.view.as_ref().map(|view| self.passes(view, places));
        let of = |at: usize| Some(passes.as_ref()?.get(at).copied().unwrap_or(0));
        let drawn = |at: usize| of(at) != Some(0) && !hidden(at);

        // A square is as wide as all of the scene is, whatever is drawn of that.
        let squares = shot.sections.iter();
        let squares = squares.filter_map(|section| Some((section, section.surface()?)));
        let mut squares: Vec<(&Section, Surface)> = squares.collect();
        let models = self.models_at(places, |at| !squares.is_empty() || drawn(at), budget);
        let plan = Plan::new(&shot.mode, shot.background);
        let (mut found, mut boxes) = (Vec::new(), Vec::new());
        let mut far_end = 0.0f64;
        for (at, placed) in models {
            let mesh = &placed.mesh;
            let why = mesh
                .as_ref()
                .map_or_else(|why| Some(*why), |mesh| mesh.stopped);
            if let Some(why) = why {
                why.spent()?;
                if drawn(at) {
                    picture.lost.push((placed.node.clone(), why));
                }
            }
            let Ok(mesh) = mesh else { continue };
            let positions = &mesh.positions;
            if !shot.sections.is_empty() {
                budget.sample(positions.len() as u64)?;
                let positions = positions.iter().map(|at| at.map(f64::from));
                boxes.extend(around(positions.map(|at| moved(&placed.to_world, &at))));
            }
            let stance = stances.get(at).copied().unwrap_or_default();
            let sides = stance.sides(placed.shown.sides);
            if !drawn(at) || sides == Sides::Neither {
                continue;
            }
            budget.sample(positions.len() as u64)?;
            let Some(bounds) = mesh.bounds() else {
                continue;
            };
            let to_camera = product(&from_world, &placed.to_world);
            let corners = corners(&bounds.map(|corner| corner.map(f64::from)));
            let ends = corners.map(|corner| moved(&to_camera, &corner));
            far_end = ends.iter().fold(far_end, |far, end| far.max(end[2]));
            found.push(Found {
                mesh: mesh.clone(),
                placed,
                plan: stance
                    .mode
                    .map_or(plan, |own| Plan::new(own, shot.background)),
                sides,
                opacity: stance.opacity(),
                passes: of(at),
                bounds,
                to_camera,
                ends,
            });
        }
        let ends = || boxes.iter().flatten().copied();
        let (wide, reach) = (wide(ends()), wide(ends().chain([[0.0; 3]])));
        squares.retain(|_| wide > 0.0);
        for (section, _) in &squares {
            let ends = section.corners(wide);
            let ends = ends.map(|corner| moved(&from_world, &corner));
            far_end = ends.iter().fold(far_end, |far, end| far.max(end[2]));
        }
        if far_end <= 0.0 {
            return Ok(None);
        }
        let stage = Stage::new(shot, far_end, reach * LEEWAY);
        // On a picture where a unit has no width there is nothing to be seen,
        // though its lines would have a width of their own.
        let seen = stage.pixels > 0.0 && stage.pixels.is_finite();
        if !seen {
            return Ok(None);
        }
        let there = places.iter().enumerate().filter(|(at, _)| !hidden(*at));
        let mut maker = Maker {
            scene: self,
            shot,
            stage,
            setting: Setting::new(self, there.map(|(_, place)| place), shot, budget)?,
            paints: Paints::default(),
            cuts: vec![Vec::new(); shot.sections.len()],
        };
        let mut models = Vec::new();
        for found in found {
            models.extend(maker.item(&found, budget)?);
        }
        // Of two lines in one place the first is seen.
        let mut items = maker.lines(budget)?;
        items.append(&mut models);
        for (section, surface) in squares {
            let mesh = Mesh::bare(Shape::Mesh, vec![0, 1, 2, 0, 2, 3]);
            let places = section.corners(wide).map(|corner| {
                let [.., far] = moved(&from_world, &corner);
                let out = 2.0 * maker.stage.leeway + LIFTED * maker.stage.pixel(far);
                moved(&from_world, &section.out_of(corner, out))
            });
            let mut square = maker.added(mesh, &places, maker.stage.own, budget)?;
            square.faces = vec![Some(surface)];
            items.push(square);
        }
        let Maker {
            stage,
            setting,
            mut paints,
            ..
        } = maker;
        picture.bare = std::mem::take(&mut paints.bare);
        Ok(Some(Staged {
            stage,
            items,
            setting,
            paints,
        }))
    }

    /// The passes of a view that draw what stands at each of these places, a bit
    /// for each pass: a pass draws a node with all that hangs from it (ECMA-363
    /// 9.8.2.3), and all of the scene where its node is the world or none.
    fn passes(&self, view: &View, places: &[Instance]) -> Vec<u32> {
        let mut world = 0;
        let mut roots: BTreeMap<usize, u32> = BTreeMap::new();
        for (pass, root) in (0..u32::BITS).zip(&view.passes) {
            match self.nodes.place(root) {
                Some(node) => *roots.entry(node).or_default() |= 1 << pass,
                None => world |= 1 << pass,
            }
        }
        let mut passes: Vec<u32> = Vec::with_capacity(places.len());
        for place in places {
            let above = place.parent.map_or(Some(&world), |at| passes.get(at));
            let own = roots.get(&place.node).copied().unwrap_or(0);
            passes.push(above.copied().unwrap_or(0) | own);
        }
        passes
    }
}

/// What a shot has of a scene, ready to be drawn.
struct Staged<'s> {
    stage: Stage,
    items: Vec<Item<'s>>,
    setting: Setting,
    paints: Paints,
}

/// A model of the scene's that a shot may have something of.
struct Found<'s> {
    placed: Placed<'s>,
    mesh: Arc<Mesh>,
    /// What is drawn of it, which sides of its faces are, and how opaque it is on
    /// top of what its materials say.
    plan: Plan,
    sides: Sides,
    opacity: f64,
    /// [`Shaders::passes`].
    passes: Option<u32>,
    /// The box round it, and where the corners of that are before the camera.
    bounds: [[f32; 3]; 2],
    ends: [[f64; 3]; 8],
    to_camera: [f64; 16],
}

/// What makes a model ready to be drawn.
struct Maker<'a, 's> {
    scene: &'s Scene<'s>,
    shot: &'a Shot,
    stage: Stage,
    setting: Setting,
    paints: Paints,
    /// For each section whose lines are drawn where it cuts what is, before the
    /// camera.
    cuts: Vec<Vec<[[f64; 3]; 2]>>,
}

impl<'s> Maker<'_, 's> {
    /// A model, or its box, with what is drawn of it, if anything is.
    fn item(
        &mut self,
        found: &Found<'s>,
        budget: &mut Budget,
    ) -> Result<Option<Item<'s>>, Refused> {
        let Placed {
            shown, to_world, ..
        } = &found.placed;
        let plan = &found.plan;
        let mut mesh = found.mesh.clone();
        let mut sides = found.sides;
        if plan.boxes {
            mesh = Arc::new(Mesh::cuboid(found.bounds));
            sides = Sides::Both;
        }
        let faces = plan.faces.filter(|_| mesh.shape == Shape::Mesh);
        let ink = plan.marks(mesh.shape);
        let mut item = Item {
            parts: &shown.model.geometry.parts,
            to_world: *to_world,
            cofactors: cofactors(to_world),
            sides,
            planes: self.stage.planes.len(),
            seen: Vec::new(),
            rows: self.stage.rows(&found.ends, i64::from(self.shot.size[1])),
            faces: self.surfaces(found, &mesh, faces, budget)?,
            marks: Vec::new(),
            inks: self.surfaces(found, &mesh, ink, budget)?,
            half: 0,
            mesh,
        };
        if item.faces.is_empty() && item.inks.is_empty() {
            return Ok(None);
        }
        let positions = &item.mesh.positions;
        budget.sample(positions.len() as u64 * self.stage.cost())?;
        budget.hold((positions.len() * size_of::<Seen>()) as u64)?;
        let places = positions
            .iter()
            .map(|position| moved(&found.to_camera, &position.map(f64::from)));
        item.seen = places.map(|at| self.stage.seen(at, item.planes)).collect();
        if !item.inks.is_empty() {
            self.mark(&mut item, plan, budget)?;
        }
        self.cut(&item, budget)?;
        Ok(Some(item))
    }

    /// Something that is not of the scene and has nothing to draw it yet: a shape
    /// whose corners are at these places before the camera, cut by so many of the
    /// planes.
    fn added(
        &self,
        mesh: Mesh,
        places: &[[f64; 3]],
        planes: usize,
        budget: &mut Budget,
    ) -> Result<Item<'s>, Refused> {
        budget.sample(places.len() as u64 * self.stage.cost())?;
        budget.hold((places.len() * size_of::<Seen>()) as u64)?;
        let height = i64::from(self.shot.size[1]);
        let rows = around(places.iter().copied())
            .map_or([0, height], |box_| self.stage.rows(&corners(&box_), height));
        let seen = places.iter().map(|at| self.stage.seen(*at, planes));
        Ok(Item {
            mesh: Arc::new(mesh),
            parts: &[],
            to_world: [0.0; 16],
            cofactors: [[0.0; 3]; 3],
            sides: Sides::Both,
            planes,
            seen: seen.collect(),
            rows,
            faces: Vec::new(),
            marks: Vec::new(),
            inks: Vec::new(),
            half: 0,
        })
    }

    /// Finds where the sections cut what is drawn of an item, whichever side of it
    /// is seen.
    fn cut(&mut self, item: &Item<'_>, budget: &mut Budget) -> Result<(), Refused> {
        let planes = self.stage.planes.iter().skip(self.stage.own);
        let sections = self.shot.sections.iter().zip(planes).zip(&mut self.cuts);
        for ((_, plane), cuts) in sections.filter(|((section, _), _)| section.lines.is_some()) {
            budget.sample(item.mesh.len() as u64)?;
            for element in (0..item.mesh.len()).filter(|element| item.draws(*element)) {
                if let Some(ends) = item.met(element, plane, self.stage.leeway) {
                    budget.keep::<[[f64; 3]; 2]>()?;
                    cuts.push(ends);
                }
            }
        }
        Ok(())
    }

    /// The lines in which the sections cut what is drawn.
    fn lines(&self, budget: &mut Budget) -> Result<Vec<Item<'s>>, Refused> {
        let mut items = Vec::new();
        for (section, ends) in self.shot.sections.iter().zip(&self.cuts) {
            let (Some(colour), false) = (section.lines, ends.is_empty()) else {
                continue;
            };
            let places = ends.as_flattened();
            let mesh = Mesh::bare(Shape::Lines, (0..places.len() as u32).collect());
            budget.hold(mesh.size())?;
            let mut item = self.added(mesh, places, self.stage.planes.len(), budget)?;
            item.marks = elements(&item.mesh, budget)?;
            item.inks = vec![Some(Surface::flat(colour, 1.0))];
            item.half = self.half();
            items.push(item);
        }
        Ok(items)
    }

    /// What draws each part of a mesh in an ink, or nothing where there is none.
    fn surfaces(
        &mut self,
        found: &Found<'_>,
        mesh: &Mesh,
        ink: Option<Ink>,
        budget: &mut Budget,
    ) -> Result<Vec<Option<Surface>>, Refused> {
        let Some(ink) = ink else {
            return Ok(Vec::new());
        };
        if let (true, Ink::Flat(colour, opacity)) = (found.plan.boxes, ink) {
            let surface = Surface::flat(colour, opacity);
            return Ok(vec![Some(surface.thinned(found.opacity))]);
        }
        let shown = &found.placed.shown;
        // A file states a part in a few bytes, whether or not anything is of it,
        // and this is for every place the model stands in.
        let parts = shown.model.geometry.parts.len().max(1);
        budget.sample((parts + mesh.diffuse.len()) as u64)?;
        budget.hold((parts * size_of::<Option<Surface>>()) as u64)?;
        let veiled = mesh.diffuse.iter().any(|[.., alpha]| *alpha < 1.0);
        let surfaces = (0..parts as u32).map(|part| {
            let of = Shaders {
                names: shown.shaders(part),
                passes: found.passes,
                veiled,
            };
            let paints = &mut self.paints;
            let surface = paints.surface(self.scene, &of, ink, &self.setting, budget)?;
            Ok(surface.map(|surface| surface.thinned(found.opacity)))
        });
        surfaces.collect()
    }

    /// Half of how wide a line is, in parts of a pixel.
    fn half(&self) -> i64 {
        let [least, most] = LINE_PIXELS;
        let width = (LINE_WIDTH * self.shot.pixels()).clamp(least, most);
        (width / 2.0 * PARTS as f64).round() as i64
    }

    /// Finds the lines and the dots an item has.
    fn mark(&self, item: &mut Item<'_>, plan: &Plan, budget: &mut Budget) -> Result<(), Refused> {
        let mesh = item.mesh.clone();
        let dots = plan.vertices.is_some() || mesh.shape == Shape::Points;
        item.half = if dots { 2 * self.half() } else { self.half() };

        if mesh.shape != Shape::Mesh && plan.vertices.is_none() {
            item.marks = elements(&mesh, budget)?;
        } else {
            let before = budget.bytes();
            let places = places(&mesh, budget)?;
            item.marks = match plan.edges {
                Some((which, _)) => edges(&mesh, &places, budget, |sides| {
                    self.choose(item, plan, which, sides)
                })?,
                None => vertices(&mesh, &places, budget)?,
            };
            budget.settle(before, size_of_val(&item.marks[..]) as u64);
        }
        // Those of a part that nothing draws are not drawn.
        let inks = std::mem::take(&mut item.inks);
        item.marks.retain(|mark| {
            let part = mesh.part(mark.element as usize);
            part.is_some_and(|part| inks.get(part as usize).is_some_and(Option::is_some))
        });
        item.inks = inks;
        Ok(())
    }

    /// Which of the sides that lie on one another is drawn as an edge, if one is.
    fn choose(&self, item: &Item<'_>, plan: &Plan, which: Edges, sides: &[Side]) -> Option<usize> {
        if plan.boxes {
            // A box's sides are of two triangles each, and what divides those is
            // no edge of it: its ends differ in more than one of their axes.
            return sides.iter().position(|side| {
                let position = |corner: u8| {
                    let corner = item.mesh.corner(side.face as usize, usize::from(corner));
                    corner.map_or(0, |corner| corner.position)
                };
                (position(side.from) ^ position(side.to())).count_ones() == 1
            });
        }
        // Where faces are drawn, only the edges of those that are.
        let shown =
            |side: &Side| item.faces.is_empty() || item.shows(&self.stage, side.face as usize);
        let first = sides.iter().position(shown)?;
        let drawn = which == Edges::Every || self.outlines(item, plan.crease, sides);
        drawn.then_some(first)
    }

    /// Whether an edge is an outline: it bounds what is seen of the surface, or
    /// it folds it by so many degrees.
    ///
    /// Faces go round an edge they share one each way where they are written as
    /// they should be. They are taken so whichever way they are written, so that
    /// a face turned about by mistake is not all outlines.
    fn outlines(&self, item: &Item<'_>, crease: f64, sides: &[Side]) -> bool {
        let Some([a, b]) = sides.first().map(|side| side.places) else {
            return false;
        };
        // The faces by the corner each has across from the edge: one that is
        // there twice over is one.
        let mut across = [None; 2];
        for side in sides {
            let corner = side.across;
            if corner == a || corner == b {
                continue;
            }
            match across {
                [None, _] => across[0] = Some(corner),
                [Some(one), None] if one != corner => across[1] = Some(corner),
                [Some(one), Some(other)] if one != corner && other != corner => return true,
                _ => {}
            }
        }
        let [Some(one), Some(other)] = across else {
            return true;
        };

        let at = |place: u32| item.seen.get(place as usize).map(|seen| seen.at);
        let front = |corner: u32| self.stage.front(&[at(a)?, at(b)?, at(corner)?]);
        let (Some(first), Some(second)) = (front(one), front(other)) else {
            return true;
        };
        if first == second {
            // Both lie on one side of it on the picture, and nothing on the
            // other.
            return true;
        }
        let world = |place: u32| {
            let position = item.mesh.positions.get(place as usize);
            let position = position.copied().unwrap_or_default();
            moved(&item.to_world, &position.map(f64::from))
        };
        let [start, end, one, other] = [a, b, one, other].map(world);
        let from =
            |to: [f64; 3]| -> [f64; 3] { std::array::from_fn(|axis| to[axis] - start[axis]) };
        let normals = [
            cross(&from(end), &from(one)),
            cross(&from(other), &from(end)),
        ];
        let [long, wide] = [0, 1].map(|which: usize| dot(&normals[which], &normals[which]).sqrt());
        let turned = dot(&normals[0], &normals[1]);
        let least = (crease - CREASE_ROUNDING).min(180.0);
        least <= 0.0 || turned <= cos(to_radians(least)) * (long * wide)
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
