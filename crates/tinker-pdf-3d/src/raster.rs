//! A view of a scene drawn.
//!
//! What a camera sees is brought onto a picture a corner at a time, cut by the
//! planes nothing beyond is seen of, and laid down as samples, sixteen to a
//! pixel, each of which keeps what is nearest it. Which faces, edges and vertices
//! of a model there are to be laid is its render mode's to say, and is found here
//! before any pixel is drawn. The picture is then drawn a window at a time, any
//! window by itself, so that the samples cost memory for that and not for all of
//! it.
//!
//! All of it is in doubles, by the operations IEEE 754 defines to the bit, but
//! for which samples a triangle has, which is in whole numbers. So a picture is
//! the same wherever it is drawn.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use tinker_pdf_math::{cos, to_radians};

use crate::budget::Budget;
use crate::clod::Mesh;
use crate::facet::{cofactors, from_to};
use crate::lighting::{LightingScheme, Setting};
use crate::mode::{Edges, Ink, Plan, RenderMode, RenderStyle};
use crate::pose::{stances, NodeOverride, Stance};
use crate::scene::{product, Instance, Name, Refused, Scene, Shape, Sides, View};
use crate::shown::Placed;
use crate::surface::{Paints, Shaders, Surface};

mod account;
mod cover;
mod cut;
mod item;
mod marks;
mod runs;
mod section;
mod stroke;
#[cfg(test)]
pub(crate) mod tests;
mod window;

use cover::{Extent, Spot, PARTS, REACH};
use cut::Plane;
use item::{Item, Seen};
use marks::{edges, elements, places, vertices, Side};
use runs::Runs;
pub use section::Section;
use window::What;

/// The part of the way to the far end of what it sees that a perspective leaves
/// out before the eye, where no near plane is stated. At the eye itself nothing
/// has a picture.
const NEAREST: f64 = 1e-6;

/// How wide a line is on the plane of the picture, and how many pixels it has at
/// least and at most.
const LINE_WIDTH: f64 = 0.75;
const LINE_PIXELS: [f64; 2] = [1.0, 64.0];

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
    /// How wide what is drawn is to be, half across, on the plane of the
    /// picture, where the place is not known before that is.
    fit: Option<f64>,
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
            fit: None,
        }
    }

    /// Along the second axis of the world with the third up, the way a scene is
    /// best laid (ECMA-363 8.3.3), with the middle of the ball round all that is
    /// drawn of it in the middle of the picture. In a perspective it is from as
    /// far as makes the ball so wide on the picture's plane, from its middle to its
    /// edge; where how far something is does not say how large it is drawn, from
    /// twice the ball's radius.
    #[must_use]
    pub fn fitting(radius: f64) -> Viewpoint {
        let [side, up, forward] = [[1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0]];
        Viewpoint {
            fit: Some(radius),
            ..Viewpoint::new(side, up, forward, [0.0; 3])
        }
    }

    /// From where a view node stands: it looks along its third axis backwards,
    /// with the second up.
    #[must_use]
    pub fn of_node(to_world: &[f64; 16]) -> Viewpoint {
        let [x, y, z, place] = columns(to_world);
        Viewpoint::new(x, y, z.map(|part| -part), place)
    }

    /// Itself, or, where it is to fit what is drawn, at the place for that.
    fn settled(
        &self,
        found: &[Found<'_>],
        shot: &Shot,
        budget: &mut Budget,
    ) -> Result<Viewpoint, Refused> {
        let Some(across) = self.fit else {
            return Ok(*self);
        };
        // The ball has its middle in that of the box round all of it, and goes to
        // what is farthest from there.
        let places = || found.iter().flat_map(Found::places);
        let counts = found.iter().map(|found| found.mesh.positions.len() as u64);
        budget.sample(2 * (counts.sum::<u64>() + 8 * found.len() as u64))?;
        let middle = around(places()).map(|[least, most]| -> [f64; 3] {
            std::array::from_fn(|axis| least[axis] / 2.0 + most[axis] / 2.0)
        });
        let middle = middle.unwrap_or_default();
        let from_middle = places().map(|at| from_to(&middle, &at));
        let radius = from_middle.map(|way| dot(&way, &way).sqrt());
        let radius = radius.filter(|radius| radius.is_finite());
        let radius = radius.fold(0.0, f64::max);
        // A ball seen from so far from its middle has an edge that is `radius` out
        // where it touches the lines from the eye, and those are as long as the
        // square of that distance less the square of the radius has for a root.
        let far = if shot.perspective {
            let scale = shot.scale / across;
            radius * (1.0 + scale * scale).sqrt()
        } else {
            2.0 * radius
        };
        let far = if far > 0.0 && far.is_finite() {
            far
        } else {
            1.0
        };
        let place = std::array::from_fn(|axis| middle[axis] - far * self.forward[axis]);
        Ok(Viewpoint {
            place,
            fit: None,
            ..*self
        })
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
    /// Whether a pixel of it has more faces that one sees through, one behind
    /// another, than there is room for, and lacks some.
    pub crowded: bool,
}

/// A view of a scene made ready, any window of which can be drawn by itself.
///
/// It has all that is shown and needs the scene no more, and several threads can
/// draw from one. What cannot be drawn is refused before there is one, and what
/// can has the same pixels whichever windows it is drawn in.
pub struct Staged {
    size: [u32; 2],
    ground: [f64; 3],
    /// What the picture is without, as [`Picture::lost`], [`Picture::bare`] and
    /// [`Picture::cut`] have it.
    pub lost: Vec<(Name, Refused)>,
    pub bare: Vec<(Name, Refused)>,
    pub cut: bool,
    bytes: u64,
    /// Nothing where nothing of the scene is before the camera.
    contents: Option<Contents>,
}

impl fmt::Debug for Staged {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut out = f.debug_struct("Staged");
        out.field("size", &self.size).field("bytes", &self.bytes);
        out.field("lost", &self.lost).field("bare", &self.bare);
        out.field("cut", &self.cut).finish_non_exhaustive()
    }
}

impl Staged {
    /// How many pixels wide and high the picture is.
    pub fn size(&self) -> [u32; 2] {
        self.size
    }

    /// How many bytes it holds, at the most.
    pub fn bytes(&self) -> u64 {
        self.bytes
    }

    /// Draws a window of the picture into `out`, row by row: so many pixels wide
    /// and high, from the one so many to the right and down from the first.
    ///
    /// Those that are not in the picture have its background, and for those that
    /// are not in `out` nothing is done. While it draws it holds up to some sixty
    /// mebibytes that are not the budget's. It answers whether a pixel lacks
    /// something for that, as [`Picture::crowded`] does.
    pub fn draw(&self, from: [u32; 2], size: [u32; 2], out: &mut [[u16; 3]]) -> bool {
        let [wide, high] = size.map(|side| side as usize);
        let count = wide.saturating_mul(high).min(out.len());
        let out = &mut out[..count];
        out.fill(self.ground.map(sixteen));
        let Some(contents) = &self.contents else {
            return false;
        };
        let ends = |axis: usize| {
            let last = from[axis].saturating_add(size[axis]);
            [from[axis], last].map(|end| end.min(self.size[axis]) as i32)
        };
        let own = Extent {
            columns: ends(0),
            rows: ends(1),
        };
        contents.draw(own, from.map(i64::from), wide, out)
    }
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

/// How many pixels wide and high a picture may be: no more than half as many as
/// there are places for.
const MAX_SIDE: u32 = 1 << 19;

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
        let before = budget.bytes();
        let drawn = budget.one(|budget| self.drawn(shot, budget))?;
        budget.settle(before, size_of_val(&drawn.pixels[..]) as u64);
        Ok(drawn)
    }

    fn drawn(&self, shot: &Shot, budget: &mut Budget) -> Result<Picture, Refused> {
        let pixels = pixels(shot.size)?;
        budget.hold(pixels * size_of::<[u16; 3]>() as u64)?;
        let staged = self.stage(shot, budget)?;
        let mut pixels = vec![[0; 3]; pixels as usize];
        let crowded = staged.draw([0; 2], shot.size, &mut pixels);
        Ok(Picture {
            size: shot.size,
            pixels,
            lost: staged.lost,
            bare: staged.bare,
            cut: staged.cut,
            crowded,
        })
    }

    /// Makes a view of the scene ready to be drawn, all of it or a part.
    ///
    /// Whatever can be refused is refused here, and as [`Scene::draw`] would: the
    /// budget is for the meshes and the textures, for what is worked out of them,
    /// and for the time that all of the picture takes. What is held is still taken
    /// from the budget when this is done.
    pub fn stage(&self, shot: &Shot, budget: &mut Budget) -> Result<Staged, Refused> {
        pixels(shot.size)?;
        let before = budget.bytes();
        let mut staged = Staged {
            size: shot.size,
            ground: shot.background,
            lost: Vec::new(),
            bare: Vec::new(),
            cut: false,
            bytes: 0,
            contents: None,
        };
        staged.contents = budget.one(|budget| {
            let Some(mut contents) = self.staged(shot, &mut staged, budget)? else {
                return Ok(None);
            };
            contents.sort(shot.size, budget)?;
            Ok(Some(contents))
        })?;
        staged.bytes = before - budget.bytes();
        Ok(staged)
    }

    /// The models of the scene as a shot has them, or nothing where nothing of
    /// it is before the camera. What the picture lacks of the scene is said in
    /// `picture`.
    fn staged(
        &self,
        shot: &Shot,
        picture: &mut Staged,
        budget: &mut Budget,
    ) -> Result<Option<Contents>, Refused> {
        if shot.viewpoint.world_to_camera().is_none() {
            return Ok(None);
        }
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
            });
        }
        let mut shot = shot.clone();
        shot.viewpoint = shot.viewpoint.settled(&found, &shot, budget)?;
        let shot = &shot;
        let Some(from_world) = shot.viewpoint.world_to_camera() else {
            return Ok(None);
        };
        let ends = found.iter().flat_map(|found| {
            let to_camera = product(&from_world, &found.placed.to_world);
            found.corners().map(|corner| moved(&to_camera, &corner)[2])
        });
        let mut far_end = ends.fold(0.0, f64::max);
        let ends = || boxes.iter().flatten().copied();
        let (wide, reach) = (wide(ends()), wide(ends().chain([[0.0; 3]])));
        squares.retain(|_| wide > 0.0);
        for (section, _) in &squares {
            let ends = section.corners(wide);
            let ends = ends.map(|corner| moved(&from_world, &corner)[2]);
            far_end = ends.into_iter().fold(far_end, f64::max);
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
            from_world,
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
        let elements = |item: &Item| item.mesh.len().max(item.marks.len());
        let elements = items.iter().map(elements).max().unwrap_or(0);
        // A plane cuts a corner off, and leaves one triangle more.
        if !What::numbers(items.len(), elements, stage.planes.len() + 1) {
            return Err(Refused::TooLarge);
        }
        Ok(Some(Contents {
            stage,
            items,
            setting,
            paints,
            ground: shot.background,
            margin: 0,
            opaque: Runs::default(),
            through: Runs::default(),
            lines: Runs::default(),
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

/// How many pixels a picture so wide and high has, if there may be one.
fn pixels([width, height]: [u32; 2]) -> Result<u64, Refused> {
    let fits = width.max(height) <= MAX_SIDE;
    let pixels = u64::from(width) * u64::from(height);
    fits.then_some(pixels).ok_or(Refused::TooLarge)
}

/// What a shot has of a scene, ready to be drawn.
struct Contents {
    stage: Stage,
    /// In the order they are drawn in.
    items: Vec<Item>,
    setting: Setting,
    paints: Paints,
    /// What is behind all of it.
    ground: [f64; 3],
    /// How many pixels round a window a line in it may have its middle in, where
    /// there is anything that may hide it.
    margin: i64,
    /// The faces that show, those that are seen through by themselves, and the
    /// lines.
    opaque: Runs,
    through: Runs,
    lines: Runs,
}

impl Contents {
    /// How near something is that lies a pixel's width before a place.
    fn limit(&self, spot: &Spot) -> f64 {
        spot.near + self.stage.slack(spot.near)
    }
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
    /// The box round it.
    bounds: [[f32; 3]; 2],
}

impl Found<'_> {
    /// The corners of the box round it, along its own axes.
    fn corners(&self) -> [[f64; 3]; 8] {
        corners(&self.bounds.map(|corner| corner.map(f64::from)))
    }

    /// Where in the world what is drawn of it is: its positions, or the corners of
    /// its box where that is drawn in its place.
    fn places(&self) -> impl Iterator<Item = [f64; 3]> + '_ {
        let cuboid = self.plan.boxes.then(|| self.corners());
        let positions = match cuboid {
            Some(_) => &[],
            None => &self.mesh.positions[..],
        };
        let positions = positions.iter().map(|at| at.map(f64::from));
        let places = cuboid.into_iter().flatten().chain(positions);
        places.map(|at| moved(&self.placed.to_world, &at))
    }
}

/// What makes a model ready to be drawn.
struct Maker<'a, 's> {
    scene: &'s Scene<'s>,
    shot: &'a Shot,
    /// Takes a place in the world to one before the camera.
    from_world: [f64; 16],
    stage: Stage,
    setting: Setting,
    paints: Paints,
    /// For each section whose lines are drawn where it cuts what is, before the
    /// camera.
    cuts: Vec<Vec<[[f64; 3]; 2]>>,
}

impl<'s> Maker<'_, 's> {
    /// A model, or its box, with what is drawn of it, if anything is.
    fn item(&mut self, found: &Found<'s>, budget: &mut Budget) -> Result<Option<Item>, Refused> {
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
            parts: shown.model.geometry.parts.clone(),
            to_world: *to_world,
            cofactors: cofactors(to_world),
            sides,
            planes: self.stage.planes.len(),
            seen: Vec::new(),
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
        let to_camera = product(&self.from_world, to_world);
        let places = positions
            .iter()
            .map(|position| moved(&to_camera, &position.map(f64::from)));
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
    ) -> Result<Item, Refused> {
        budget.sample(places.len() as u64 * self.stage.cost())?;
        budget.hold((places.len() * size_of::<Seen>()) as u64)?;
        let seen = places.iter().map(|at| self.stage.seen(*at, planes));
        Ok(Item {
            mesh: Arc::new(mesh),
            parts: Arc::default(),
            to_world: [0.0; 16],
            cofactors: [[0.0; 3]; 3],
            sides: Sides::Both,
            planes,
            seen: seen.collect(),
            faces: Vec::new(),
            marks: Vec::new(),
            inks: Vec::new(),
            half: 0,
        })
    }

    /// Finds where the sections cut what is drawn of an item, whichever side of it
    /// is seen.
    fn cut(&mut self, item: &Item, budget: &mut Budget) -> Result<(), Refused> {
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
    fn lines(&self, budget: &mut Budget) -> Result<Vec<Item>, Refused> {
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
    fn mark(&self, item: &mut Item, plan: &Plan, budget: &mut Budget) -> Result<(), Refused> {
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
    fn choose(&self, item: &Item, plan: &Plan, which: Edges, sides: &[Side]) -> Option<usize> {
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
    fn outlines(&self, item: &Item, crease: f64, sides: &[Side]) -> bool {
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
