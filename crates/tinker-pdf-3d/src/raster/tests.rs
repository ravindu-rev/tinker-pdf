//! Pictures held to what the formulas of the standards put where: a scene of
//! boxes is looked at by the test's own rays, one through each sample, and its
//! edges are laid where the test's own distances have them.

use super::cover::SAMPLES;
use super::*;
use crate::budget::MAX_DRAWN_SAMPLES;
use crate::scene::{Content, ImageFormat, Part, TextureChannels};
use crate::texture::Image;
use crate::write::Noise;

#[path = "../../tests/support/mod.rs"]
pub(crate) mod support;
use support::{cube, file, model, model_from, moved, plain, texture, view, view_of};
use support::{Layer, Light, Matrix, Mesh as Shaped, Paint, Set, HERE};

pub(crate) type Vector = [f64; 3];

pub(crate) fn plus(a: Vector, b: Vector, times: f64) -> Vector {
    std::array::from_fn(|axis| a[axis] + b[axis] * times)
}

pub(crate) fn sized(a: Vector) -> Vector {
    let length = dot(&a, &a).sqrt();
    a.map(|part| part / length)
}

/// A camera at `from` that looks at `to`, with the third axis of the world up
/// the picture. What is to its right is what a person there has to the right.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Eye {
    pub(crate) from: Vector,
    pub(crate) right: Vector,
    pub(crate) up: Vector,
    pub(crate) forward: Vector,
}

impl Eye {
    pub(crate) fn new(from: Vector, to: Vector) -> Eye {
        let forward = sized(plus(to, from, -1.0));
        let right = sized(cross(&forward, &[0.0, 0.0, 1.0]));
        Eye {
            from,
            right,
            up: cross(&right, &forward),
            forward,
        }
    }

    /// The same camera as a document may write it: with its first axis to the
    /// left, as a matrix that only turns and moves has it, or to the right.
    pub(crate) fn viewpoints(&self) -> [Viewpoint; 2] {
        let left = self.right.map(|part| -part);
        [left, self.right].map(|side| Viewpoint::new(side, self.up, self.forward, self.from))
    }
}

/// A box as long as two along each of its axes, which a node turns by the angle
/// whose cosine is `turn[0]` and whose sine is `turn[1]` about its third axis,
/// makes `size` times as large and puts somewhere.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Block {
    pub(crate) turn: [f64; 2],
    pub(crate) size: f64,
    pub(crate) at: Vector,
}

impl Block {
    fn matrix(&self) -> Matrix {
        let [c, s] = self.turn.map(|part| (part * self.size) as f32);
        let [x, y, z] = self.at.map(|part| part as f32);
        let size = self.size as f32;
        [
            c, s, 0.0, 0.0, -s, c, 0.0, 0.0, 0.0, 0.0, size, 0.0, x, y, z, 1.0,
        ]
    }

    /// Where a corner of it is, by its number: a bit for each axis, as the
    /// writer's cube has them.
    pub(crate) fn corner(&self, corner: usize) -> Vector {
        let [x, y, z] = [0, 1, 2].map(|axis| if corner >> axis & 1 == 1 { 1.0 } else { -1.0 });
        let [c, s] = self.turn;
        plus(self.at, [x * c - y * s, x * s + y * c, z], self.size)
    }

    /// A direction in its own space.
    fn own(&self, v: Vector) -> Vector {
        let [c, s] = self.turn;
        [v[0] * c + v[1] * s, v[1] * c - v[0] * s, v[2]].map(|part| part / self.size)
    }

    /// Where a ray meets it: how far along it goes in and through which side, and
    /// the same for where it comes out. A side is told as the writer's cube
    /// numbers it, two for each axis, the lower first.
    fn met(&self, from: Vector, along: Vector) -> Option<[(f64, usize); 2]> {
        let (from, along) = (self.own(plus(from, self.at, -1.0)), self.own(along));
        let mut enters = (f64::NEG_INFINITY, 0);
        let mut leaves = (f64::INFINITY, 0);
        for axis in 0..3 {
            let mut ends = [-1.0, 1.0].map(|side| (side - from[axis]) / along[axis]);
            let mut sides = [2 * axis, 2 * axis + 1];
            if ends[0] > ends[1] {
                ends.reverse();
                sides.reverse();
            }
            if ends[0] > enters.0 {
                enters = (ends[0], sides[0]);
            }
            if ends[1] < leaves.0 {
                leaves = (ends[1], sides[1]);
            }
        }
        (enters.0 < leaves.0).then_some([enters, leaves])
    }

    /// Where a section cuts its sides, by each it does: from one place to another.
    /// A side that lies in the plane or only touches it is not cut.
    fn through(&self, section: &Section) -> Vec<(usize, [Vector; 2])> {
        let cut = |side: usize| {
            let axis = side / 2;
            let first = (side & 1) << axis;
            let [u, v] = [1, 2].map(|next| 1usize << ((axis + next) % 3));
            let round = [first, first | u, first | u | v, first | v];
            let round = round.map(|corner| self.corner(corner));
            let mut places = Vec::new();
            for (one, other) in round.iter().zip(round.iter().cycle().skip(1)) {
                let [here, there] = [one, other].map(|at| {
                    let past = past(section, *at);
                    if past.abs() < IN_PLANE {
                        0.0
                    } else {
                        past
                    }
                });
                if here == 0.0 {
                    places.push(*one);
                }
                if here * there < 0.0 {
                    let share = here / (here - there);
                    places.push(plus(*one, plus(*other, *one, -1.0), share));
                }
            }
            Some((side, places.try_into().ok()?))
        };
        (0..6).filter_map(cut).collect()
    }
}

/// How far a place is on the side of a section that is cut away.
fn past(section: &Section, at: Vector) -> f64 {
    dot(&section.axes[0], &plus(at, section.centre, -1.0))
}

/// What is no farther from a section than this lies in its plane, and the square
/// that shows it is so far out of that.
const IN_PLANE: f64 = 0.00001;

/// Which lines or dots of the blocks a mode draws.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Lines {
    /// The edges of the triangles: a block's own, and one across each side.
    All,
    /// A block's own twelve.
    Twelve,
    /// Those of the twelve where it folds by so many degrees or bounds what is
    /// seen of it.
    From(f64),
    /// Its corners.
    Corners,
}

/// What a picture is taken of and how, as the test knows it.
pub(crate) struct Truth<'s> {
    blocks: &'s [Block],
    /// Whether the front and the back of the blocks' sides are drawn.
    sides: [bool; 2],
    eye: Eye,
    shot: Shot,
    /// The one colour of the sides, or nothing where each has its own; and how
    /// opaque those of each block are. Or nothing where no side is drawn.
    pub(crate) faces: Option<(Option<Vector>, [f64; 2])>,
    /// The same of the lines or the dots.
    pub(crate) lines: Option<(Lines, Option<Vector>, [f64; 2])>,
    /// How wide the squares of its sections are.
    pub(crate) wide: f64,
}

/// A side of a block where a ray meets it. After the blocks come the squares of
/// the sections, which have one side.
#[derive(Clone, Copy, Debug)]
struct Met {
    /// How far from the plane of the eye.
    far: f64,
    block: usize,
    side: usize,
}

/// Two places on the picture and what is between them.
type Between = [[f64; 2]; 2];

/// An edge or a corner of a block on the picture, or where a section cuts it.
struct Laid {
    ends: Between,
    /// Half of how many pixels wide it is.
    half: f64,
    /// Places along it, eight to a pixel: how far each is from the plane of the
    /// eye, and what is seen of the line there, or nothing where it is hidden.
    /// And whether that is sure.
    places: Vec<(f64, Option<Vector>, bool)>,
}

const COLOURS: [Vector; 6] = [
    [1.0, 0.0, 0.0],
    [0.0, 1.0, 0.0],
    [0.0, 0.0, 1.0],
    [1.0, 1.0, 0.0],
    [0.0, 1.0, 1.0],
    [1.0, 0.0, 1.0],
];
/// The colour of each side of the first block, and half of it for the second.
fn colour(block: usize, side: usize) -> Vector {
    COLOURS[side].map(|part| part / (1 + block) as f64)
}

const SHADERS: [[&str; 6]; 2] = [
    ["a0", "a1", "a2", "a3", "a4", "a5"],
    ["b0", "b1", "b2", "b3", "b4", "b5"],
];

/// A scene of blocks, each side of each in a colour of its own.
pub(crate) fn scene(blocks: &[Block], sides: u32) -> Scene<'static> {
    parsed(&of_blocks(blocks, sides, [1.0; 2], false))
}

/// Blocks that are so opaque each, or in their place shapes whose boxes they
/// are.
pub(crate) fn of_blocks(
    blocks: &[Block],
    sides: u32,
    opacity: [f32; 2],
    boxes: bool,
) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    for (block, shaders) in blocks.iter().zip(SHADERS) {
        let name = shaders[0];
        out.push(model_from(name, &[("", block.matrix())], name, sides));
        let parts = shaders.each_ref().map(std::slice::from_ref);
        let mut mesh = cube(name, 2.0, &parts);
        for face in &mut mesh.faces {
            face.2 = face.1;
        }
        if boxes {
            // Four corners, no two of them on one edge.
            mesh.positions = [0, 3, 5, 6].map(|corner| mesh.positions[corner]).to_vec();
            let faces = [[0, 1, 2], [0, 2, 3], [0, 3, 1], [1, 3, 2]];
            mesh.faces = faces.map(|corners| (corners, 0, 0)).to_vec();
        }
        out.extend(mesh.blocks());
    }
    for (block, shaders) in SHADERS.iter().enumerate() {
        for (side, name) in shaders.iter().enumerate() {
            let mut paint = Paint::new(name, colour(block, side).map(|part| part as f32));
            paint.lit = false;
            paint.opacity = opacity[block];
            out.extend(paint.blocks());
        }
    }
    out
}

/// Files whose pictures have something in them, for the fuzz target.
pub(crate) fn seeds() -> Vec<(&'static str, Vec<u8>)> {
    let mut boxes = of_blocks(&BLOCKS, 1, [1.0, 0.5], false);
    // Up its third axis, from where both can be seen.
    boxes.push(view("from-above", &[("", moved([0.5, -0.5, 8.0]))]));
    let mut sets = of_sets();
    sets.push(view("from-above", &[("", moved([1.0, 0.0, 12.0]))]));
    vec![
        ("seen-boxes", file(&boxes)),
        ("seen-lines-and-points", file(&sets)),
        ("seen-in-its-own-light", file(&of_lights())),
    ]
}

/// A box under a light of each kind, whose two shaders lay five textures on it,
/// wrapped round it in every way there is, each in one of the two passes of a
/// view in fog.
fn of_lights() -> Vec<Vec<u8>> {
    let mut mesh = cube("box", 2.0, &[&["paint", "glass"]]);
    let coordinates = mesh
        .positions
        .iter()
        .map(|[x, y, z]| [x + z, y - z, 0.0, 1.0]);
    let coordinates = (2, coordinates.collect());
    mesh.layers = vec![coordinates; 3];
    let layer = |channel: u32, mode: u8, blend: u8| Layer {
        channel,
        mode,
        blend,
        alpha: blend == 3,
        repeated: [true; 2],
        intensity: 0.75,
        ..Layer::new("checks")
    };
    let mut paint = Paint::new("paint", [0.9, 0.7, 0.5]);
    (paint.specular, paint.reflectivity) = ([0.5; 3], 0.25);
    paint.layers = vec![layer(0, 0, 0), layer(1, 1, 3), layer(2, 2, 1)];
    let mut glass = Paint::new("glass", [0.5, 0.7, 0.9]);
    (glass.opacity, glass.passes, glass.test) = (0.5, 0b10, Some((0x614, 0.25)));
    glass.layers = vec![layer(0, 3, 3), layer(1, 4, 1)];
    let samples = [[250, 200, 150, 255], [20, 40, 60, 128]];
    let image = plain(
        [2, 2],
        4,
        &[samples, [samples[1], samples[0]]].concat().concat(),
    );

    let mut blocks = vec![model("box", &[("", HERE)], "box")];
    blocks.extend(mesh.blocks());
    blocks.extend([paint, glass].iter().flat_map(Paint::blocks));
    blocks.extend(texture("checks", [2, 2], 0x0F, &[(2, 0x0F, &image)]));
    for (kind, name) in (0..).zip(["everywhere", "far-off", "lamp", "spot"]) {
        // Beside where the box is seen from without a view of its own.
        let mut light = Light::new(name, kind, moved([1.0, 0.5, 4.0]));
        (light.colour, light.shines, light.smooth) = ([0.4; 3], true, true);
        light.weakens = [0.5, 0.1, 0.01];
        blocks.extend(light.blocks());
    }
    let from = [("", moved([0.5, -0.5, 8.0]))];
    let fog = (2, [0.3, 0.4, 0.5, 0.5], [1.0, 20.0]);
    blocks.extend(view_of("from-above", &from, &["", "box"], fog));
    blocks
}

/// What decodes the images of [`support::plain`].
pub(crate) fn plainly(_: ImageFormat, bytes: &[u8], _: &mut Budget) -> Result<Image, Refused> {
    let [width, height, each, samples @ ..] = bytes else {
        return Err(Refused::CutOff);
    };
    let channels = match each {
        1 => TextureChannels::Grey,
        2 => TextureChannels::GreyAlpha,
        3 => TextureChannels::Rgb,
        4 => TextureChannels::Rgba,
        _ => return Err(Refused::Broken),
    };
    Ok(Image {
        width: (*width).into(),
        height: (*height).into(),
        channels,
        samples: samples.to_vec(),
    })
}

#[track_caller]
pub(crate) fn parsed(blocks: &[Vec<u8>]) -> Scene<'static> {
    let file = file(blocks);
    let scene = Scene::parse(&file).expect("a file").into_owned();
    assert_eq!(scene.warnings, []);
    scene.with_decoder(plainly)
}

/// All of a scene that there is to draw.
#[track_caller]
pub(crate) fn drawn(scene: &Scene<'_>, shot: &Shot) -> Picture {
    let picture = scene.draw(shot, &mut Budget::new()).expect("draws");
    assert_eq!((&picture.lost[..], &picture.bare[..]), (&[][..], &[][..]));
    assert_eq!(picture.size, shot.size);
    picture
}

/// A colour under another that is so opaque.
pub(crate) fn under(colour: Vector, over: Vector, opacity: f64) -> Vector {
    std::array::from_fn(|part| over[part] * opacity + colour[part] * (1.0 - opacity))
}

impl<'s> Truth<'s> {
    /// The blocks with each side in its own colour and nothing else.
    pub(crate) fn new(blocks: &'s [Block], sides: u32, eye: Eye, shot: &Shot) -> Truth<'s> {
        Truth {
            blocks,
            sides: [sides & 1 == 1, sides & 2 == 2],
            eye,
            shot: shot.clone(),
            faces: Some((None, [1.0; 2])),
            lines: None,
            wide: 0.0,
        }
    }

    /// How many pixels wide something one unit wide is, one unit from the eye.
    fn unit(&self) -> f64 {
        self.shot.scale * self.shot.to_pixels[0]
    }

    fn middle(&self) -> [f64; 2] {
        self.shot.size.map(|size| f64::from(size) / 2.0)
    }

    /// The planes nothing is seen beyond.
    fn planes(&self) -> [f64; 2] {
        let Shot { near, far, .. } = self.shot;
        [near.unwrap_or(0.0), far.unwrap_or(f64::INFINITY)]
    }

    /// The sides a ray through a place on the picture meets, the nearest first.
    /// The place is in pixels.
    fn met(&self, [x, y]: [f64; 2]) -> Vec<Met> {
        let [across, down] = self.middle();
        let [x, y] = [(x - across) / self.unit(), (down - y) / self.unit()];
        let off = plus(plus([0.0; 3], self.eye.right, x), self.eye.up, y);
        // How far along the ray something is, is how far from the eye's plane.
        let (from, along) = if self.shot.perspective {
            (self.eye.from, plus(off, self.eye.forward, 1.0))
        } else {
            (plus(self.eye.from, off, 1.0), self.eye.forward)
        };
        let [near, last] = self.planes();
        let within = |far: f64| far > near && far < last;
        let sections = &self.shot.sections;
        let mut met = Vec::with_capacity(4);
        for (block, own) in self.blocks.iter().enumerate() {
            let ends = own.met(from, along).into_iter().flatten().zip(self.sides);
            for ((far, side), drawn) in ends {
                let at = plus(from, along, far);
                let away = sections.iter().any(|own| past(own, at) > IN_PLANE);
                if drawn && within(far) && !away {
                    met.push(Met { far, block, side });
                }
            }
        }
        for (block, own) in (self.blocks.len()..).zip(sections) {
            let [away, ways @ ..] = &own.axes;
            let middle = plus(own.centre, *away, IN_PLANE);
            let far = dot(away, &plus(middle, from, -1.0)) / dot(away, &along);
            let at = plus(plus(from, along, far), middle, -1.0);
            let mut ways = ways.iter().map(|way| dot(way, &at).abs());
            let inside = ways.all(|off| off < self.wide / 2.0);
            if own.square.is_some() && within(far) && inside {
                met.push(Met {
                    far,
                    block,
                    side: 0,
                });
            }
        }
        met.sort_by(|one, other| one.far.total_cmp(&other.far));
        met
    }

    /// Whether one side of a block is seen from its front.
    fn front(&self, block: usize, side: usize) -> bool {
        let block = &self.blocks[block];
        let sign = if side & 1 == 1 { 1.0 } else { -1.0 };
        if self.shot.perspective {
            block.own(plus(self.eye.from, block.at, -1.0))[side / 2] * sign > 1.0
        } else {
            block.own(self.eye.forward)[side / 2] * sign < 0.0
        }
    }

    /// The colour of a side and how opaque it is, where its like are drawn.
    fn ink(&self, Met { block, side, .. }: &Met) -> Option<(Vector, f64)> {
        if let Some(section) = block.checked_sub(self.blocks.len()) {
            return self.shot.sections[section].square;
        }
        let (one, opacity) = self.faces?;
        Some((one.unwrap_or(colour(*block, *side)), opacity[*block]))
    }

    /// Lays sides over a colour, each nearer than the one before it.
    fn over<'m>(&self, mut colour: Vector, sides: impl Iterator<Item = &'m Met>) -> Vector {
        for (own, opacity) in sides.filter_map(|met| self.ink(met)) {
            colour = under(colour, own, opacity);
        }
        colour
    }

    /// The lines there are to be laid, by the corners at their ends and by the
    /// sides they are on, of one block.
    fn marks(&self, block: usize) -> Vec<([usize; 2], Vec<usize>)> {
        let Some((lines, ..)) = self.lines else {
            return Vec::new();
        };
        let on = |corner: usize, axis: usize| 2 * axis + (corner >> axis & 1);
        let mut marks = Vec::new();
        for corner in 0..8usize {
            if lines == Lines::Corners {
                marks.push(([corner; 2], vec![on(corner, 0)]));
                continue;
            }
            for axis in (0..3).filter(|axis| corner >> axis & 1 == 0) {
                let sides = [(axis + 1) % 3, (axis + 2) % 3].map(|axis| on(corner, axis));
                let [one, other] = sides.map(|side| self.front(block, side));
                let folds = match lines {
                    Lines::From(angle) => angle <= 90.0 || one != other,
                    _ => true,
                };
                if folds {
                    marks.push(([corner, corner | 1 << axis], sides.to_vec()));
                }
            }
        }
        if lines == Lines::All {
            for side in 0..6 {
                let axis = side / 2;
                let first = (side & 1) << axis;
                marks.push(([first, first | (7 & !(1 << axis))], vec![side]));
            }
        }
        // Where sides are drawn, only the edges of those that are.
        let drawn = |side: &usize| self.sides[usize::from(!self.front(block, *side))];
        marks.retain(|(_, sides)| self.faces.is_none() || sides.iter().any(drawn));
        marks
    }

    /// Lays the lines on the picture.
    fn laid(&self) -> Vec<Laid> {
        // Three quarters of a unit of the plane wide, and a dot twice that.
        let half = (0.75 * self.shot.to_pixels[0]).max(1.0) / 2.0;
        let mut laid = Vec::new();
        let sections = self.shot.sections.iter().enumerate();
        let sections = sections.filter_map(|(which, own)| Some((which, own, own.lines?)));
        for (which, section, ink) in sections {
            for (block, own) in self.blocks.iter().enumerate() {
                for (side, ends) in own.through(section) {
                    let ends = self.kept(ends, Some(which));
                    let line = |ends| self.line(ends, half, block, &[side], (ink, 1.0));
                    laid.extend(ends.and_then(line));
                }
            }
        }
        let Some((lines, one, opacity)) = self.lines else {
            return laid;
        };
        let half = if lines == Lines::Corners {
            2.0 * half
        } else {
            half
        };
        for (block, own) in self.blocks.iter().enumerate() {
            for (corners, sides) in self.marks(block) {
                // A line's own colour is that of the first side it is on.
                let side = sides.iter().min().copied().expect("a side");
                let ink = (one.unwrap_or(colour(block, side)), opacity[block]);
                let ends = corners.map(|corner| own.corner(corner));
                let line = |ends| self.line(ends, half, block, &sides, ink);
                laid.extend(self.kept(ends, None).and_then(line));
            }
        }
        laid
    }

    /// What of a line no section cuts away, but for the one it shows, if it shows
    /// one.
    fn kept(&self, mut ends: [Vector; 2], shows: Option<usize>) -> Option<[Vector; 2]> {
        let sections = self.shot.sections.iter().enumerate();
        for (_, section) in sections.filter(|(which, _)| shows != Some(*which)) {
            let [here, there] = ends.map(|end| past(section, end));
            match [here, there].map(|past| past > IN_PLANE) {
                [true, true] => return None,
                [false, false] => {}
                [here_too, _] => {
                    let meets = plus(ends[0], plus(ends[1], ends[0], -1.0), here / (here - there));
                    ends[usize::from(!here_too)] = meets;
                }
            }
        }
        Some(ends)
    }

    /// The ends of a line as the camera has them, without what of it is beyond a
    /// plane, and where they are on the picture.
    fn ends(&self, ends: [Vector; 2]) -> Option<([Vector; 2], Between)> {
        let Eye {
            from,
            right,
            up,
            forward,
        } = self.eye;
        let mut ends = ends.map(|end| {
            let to = plus(end, from, -1.0);
            [&right, &up, &forward].map(|axis| dot(&to, axis))
        });
        let [near, last] = self.planes();
        if ends.iter().all(|end| end[2] <= near) || ends.iter().all(|end| end[2] >= last) {
            return None;
        }
        for which in 0..2 {
            let (end, other) = (ends[which], ends[1 - which]);
            for plane in [near, last] {
                if (end[2] > plane) != (other[2] > plane) && (end[2] > plane) == (plane == last) {
                    let share = (plane - end[2]) / (other[2] - end[2]);
                    ends[which] = plus(end, plus(other, end, -1.0), share);
                }
            }
        }
        let [across, down] = self.middle();
        let on = |end: Vector| {
            let [x, y] = [end[0], end[1]].map(|part| part / self.away(end[2]) * self.unit());
            [across + x, down - y]
        };
        Some((ends, ends.map(on)))
    }

    /// By how much what is so far away is smaller than what is one unit away.
    fn away(&self, far: f64) -> f64 {
        if self.shot.perspective {
            far
        } else {
            1.0
        }
    }

    /// A line of a block's on these of its sides, in a colour and so opaque.
    fn line(
        &self,
        ends: [Vector; 2],
        half: f64,
        block: usize,
        sides: &[usize],
        (own, opacity): (Vector, f64),
    ) -> Option<Laid> {
        let ([a, b], [from, to]) = self.ends(ends)?;
        let whole = [to[0] - from[0], to[1] - from[1]];
        let count = (8.0 * whole[0].hypot(whole[1])).ceil().max(1.0);

        // Nothing is behind a line that is seen through but what is behind all.
        let squares = self.shot.sections.iter().any(|own| own.square.is_some());
        assert!(opacity == 1.0 || (self.faces.is_none() && !squares));
        let own = under(self.shot.background, own, opacity);
        let place = |which: u32| {
            let share = (f64::from(which) + 0.5) / count;
            let at = [0, 1].map(|axis: usize| from[axis] + whole[axis] * share);
            // How far that is: by the place of the line itself that a camera
            // puts there.
            let part = if from == to {
                0.0
            } else {
                // Of `a + (b - a) * part`, the part whose picture is as far
                // along as `at` is, both sides times how far away it is.
                let wide = usize::from(whole[0].abs() < whole[1].abs());
                let sign = [1.0, -1.0][wide];
                let slope = (at[wide] - self.middle()[wide]) * sign / self.unit();
                let [x, y] = [a, b].map(|end| end[wide] - slope * self.away(end[2]));
                x / (x - y)
            };
            let own_far = a[2] + (b[2] - a[2]) * part;
            let size = self.away(own_far) / self.unit();
            let before = |at: [f64; 2]| {
                let mut met = self.met(at);
                met.retain(|met| met.block != block || !sides.contains(&met.side));
                met.retain(|met| own_far - met.far > size);
                met
            };
            let here = before(at);
            let clear = here.iter().all(|met| own_far - met.far > 4.0 * size);
            let sure = clear
                && BESIDE
                    .iter()
                    .all(|by| same(&before(beside(at, *by)), &here));
            let opaque = |met: &Met| self.ink(met).is_some_and(|(_, opaque)| opaque == 1.0);
            let hidden = here.iter().any(opaque);
            let colour = self.over(own, here.iter().rev());
            (own_far, (!hidden).then_some(colour), sure)
        };
        Some(Laid {
            ends: [from, to],
            half,
            places: (0..count as u32).map(place).collect(),
        })
    }

    /// What the lines show at a place of the picture, where one is there and
    /// seen; or `None` where that is not sure.
    fn lined(&self, laid: &[&Laid], at: [f64; 2]) -> Option<Option<Vector>> {
        let mut nearest: Option<(f64, Vector)> = None;
        for line in laid {
            let (share, distance) = nearest_to(&line.ends, at);
            if distance > line.half + 1.0 / 128.0 {
                continue;
            }
            let places = &line.places;
            let which = ((share * places.len() as f64) as usize).min(places.len() - 1);
            let (far, seen, _) = places[which];
            let round = &places[which.saturating_sub(2)..places.len().min(which + 3)];
            if round.iter().any(|place| !place.2 || place.1 != seen) {
                return None;
            }
            let Some(colour) = seen else { continue };
            if distance > line.half - 1.0 / 128.0 {
                return None;
            }
            if let Some((other, shown)) = nearest {
                let size = self.away(far) / self.unit();
                if (far - other).abs() < 2.0 * size && colour != shown {
                    return None;
                }
                if far >= other {
                    continue;
                }
            }
            nearest = Some((far, colour));
        }
        Some(nearest.map(|(_, colour)| colour))
    }

    /// The colour of a pixel, by its upper left corner, and whether all of it is
    /// of one; or nothing where one of its samples is so near an edge that
    /// rounding a corner may move it over.
    ///
    /// `edges` are those of the blocks and of the squares, whichever of them are
    /// drawn.
    fn pixel(&self, edges: &[Between], laid: &[Laid], corner: [f64; 2]) -> Option<(Vector, bool)> {
        let middle = beside(corner, [0.5; 2]);
        let near = |ends: &Between, most: f64| nearest_to(ends, middle).1 < most;
        let laid = laid.iter().filter(|line| near(&line.ends, line.half + 1.0));
        let laid: Vec<&Laid> = laid.collect();
        let over = |seen: &[Met]| self.over(self.shot.background, seen.iter().rev());
        if laid.is_empty() && !edges.iter().any(|ends| near(ends, 1.0)) {
            // Two sides cross along a line, and a line that crosses a pixel has a
            // corner of it to either side.
            let seen = self.met(middle);
            let ends = [[-0.6, -0.6], [0.6, -0.6], [-0.6, 0.6], [0.6, 0.6]];
            if ends
                .iter()
                .all(|by| same(&self.met(beside(middle, *by)), &seen))
            {
                return Some((over(&seen), true));
            }
        }
        let mut sum = [0.0; 3];
        let mut first = None;
        let mut one = true;
        for sample in 0..16 {
            let at = [sample % 4, sample / 4].map(|step| (2 * step + 1) as f64 / 8.0);
            let at = beside(corner, at);
            let colour = match self.lined(&laid, at)? {
                Some(colour) => colour,
                None => {
                    let seen = self.met(at);
                    if !BESIDE
                        .iter()
                        .all(|by| same(&self.met(beside(at, *by)), &seen))
                    {
                        return None;
                    }
                    over(&seen)
                }
            };
            one &= *first.get_or_insert(colour) == colour;
            sum = plus(sum, colour, 1.0);
        }
        Some((sum.map(|sum| sum / 16.0), one))
    }

    /// Holds the scene's picture to all this, pixel by pixel, of which not more
    /// than one in so many may be left out as unsure.
    #[track_caller]
    pub(crate) fn holds(&self, picture: &Picture, one_in: usize) {
        let width = self.shot.size[0] as usize;
        let laid = self.laid();
        let mut edges = Vec::new();
        for block in self.blocks {
            for corner in 0..8usize {
                for other in [1, 2, 4].map(|axis| corner | axis) {
                    let ends = [corner, other].map(|corner| block.corner(corner));
                    edges.extend(self.ends(ends).map(|(_, ends)| ends));
                }
            }
        }
        for section in &self.shot.sections {
            let [_, across, up] = section.axes;
            let half = self.wide / 2.0;
            let corner = |[x, y]: [f64; 2]| {
                let along = plus(section.centre, across, x * half);
                plus(along, up, y * half)
            };
            let round = [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]].map(corner);
            for (one, other) in round.iter().zip(round.iter().cycle().skip(1)) {
                edges.extend(self.ends([*one, *other]).map(|(_, ends)| ends));
            }
        }
        let (mut mixed, mut left_out) = (0, 0);
        for (pixel, drawn) in picture.pixels.iter().enumerate() {
            let corner = [pixel % width, pixel / width].map(|at| at as f64);
            let Some((colour, one)) = self.pixel(&edges, &laid, corner) else {
                left_out += 1;
                continue;
            };
            mixed += usize::from(!one);
            let wanted = colour.map(|part| (part * 65535.0).round() as i32);
            for (drawn, wanted) in drawn.iter().zip(wanted) {
                let far = (i32::from(*drawn) - wanted).abs();
                assert!(far <= 1, "at {corner:?}: {drawn}, and not {wanted}");
            }
        }
        // There is something to see, edges among it, and little of it unsure.
        assert!(mixed > 50, "{mixed} pixels lie on an edge");
        let all = picture.pixels.len();
        assert!(
            left_out < all / one_in,
            "{left_out} of {all} pixels are unsure"
        );
    }
}

/// The share of the way between two places that another is nearest, and how far
/// that is from it.
fn nearest_to([from, to]: &Between, at: [f64; 2]) -> (f64, f64) {
    let whole = [to[0] - from[0], to[1] - from[1]];
    let off = [at[0] - from[0], at[1] - from[1]];
    let square = whole[0] * whole[0] + whole[1] * whole[1];
    let along = off[0] * whole[0] + off[1] * whole[1];
    let share = if square > 0.0 {
        (along / square).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let aside = [0, 1].map(|axis: usize| off[axis] - whole[axis] * share);
    (share, aside[0].hypot(aside[1]))
}

/// Four places as near another as rounding may move it.
const BESIDE: [[f64; 2]; 4] = [
    [1.0 / 64.0, 0.0],
    [-1.0 / 64.0, 0.0],
    [0.0, 1.0 / 64.0],
    [0.0, -1.0 / 64.0],
];

fn beside(at: [f64; 2], by: [f64; 2]) -> [f64; 2] {
    [at[0] + by[0], at[1] + by[1]]
}

/// Whether two rays meet the same sides in the same order.
fn same(one: &[Met], other: &[Met]) -> bool {
    let alike = |(one, other): (&Met, &Met)| (one.block, one.side) == (other.block, other.side);
    one.len() == other.len() && one.iter().zip(other).all(alike)
}

/// Two boxes, the second of which runs into the first.
pub(crate) const BLOCKS: [Block; 2] = [
    Block {
        turn: [0.8, 0.6],
        size: 1.0,
        at: [0.25, -0.5, 0.125],
    },
    Block {
        turn: [0.6, -0.8],
        size: 0.5,
        at: [1.25, -0.75, 0.75],
    },
];

pub(crate) const SIZE: [u32; 2] = [63, 47];

#[test]
fn a_cube_lands_where_the_camera_puts_it() {
    let far = Eye::new([4.0, -6.0, 3.0], [0.4, -0.5, 0.2]);
    let within = Eye::new([0.3, -0.6, 0.1], [2.0, 1.5, 0.75]);
    // Table 305: `/PS` across the picture's width and `/FOV` 40 degrees, whose
    // half has this tangent; and `/OS` 13 with nothing to fit.
    let perspective = 63.0 / (2.0 * 0.363_970_234_266_202_4);
    type Planes = [Option<f64>; 2];
    let views: [(Eye, bool, f64, Planes, u32); 8] = [
        (far, true, perspective, [None, None], 3),
        (far, false, 13.0, [None, None], 3),
        // Cut open by a plane before the camera, and cut off by one behind.
        (far, true, perspective, [Some(6.25), None], 3),
        (far, false, 13.0, [Some(6.25), Some(7.5)], 3),
        (far, true, perspective, [None, Some(7.0)], 3),
        // The backs alone, which are the far sides of the boxes.
        (far, true, perspective, [None, None], 2),
        (far, false, 13.0, [Some(6.25), None], 1),
        // From among them, where only planes a picture has none of are lost.
        (within, true, 26.0, [None, None], 3),
    ];
    for (eye, perspective, scale, planes, sides) in views {
        let [one, other] = eye.viewpoints();
        let mut shot = Shot::new(SIZE, one);
        shot.perspective = perspective;
        shot.scale = scale;
        [shot.near, shot.far] = planes;
        shot.background = [0.25, 0.5, 0.75];
        let scene = scene(&BLOCKS, sides);
        let picture = drawn(&scene, &shot);
        Truth::new(&BLOCKS, sides, eye, &shot).holds(&picture, 20);
        // Whichever way along its first axis the camera is written.
        shot.viewpoint = other;
        assert_eq!(drawn(&scene, &shot), picture);
    }
}

#[test]
fn each_mode_draws_what_its_row_says() {
    use RenderStyle as Style;
    const FACE: Vector = [0.2, 0.9, 0.4];
    // The second block is half as opaque as the first. A mode that is seen
    // through leaves two fifths of that, or of its own colour.
    let own = Some((None, [1.0, 0.5]));
    let through = Some((None, [0.4, 0.2]));
    let flat = |opacity| Some((Some(FACE), [opacity; 2]));
    let hiding = Some((Some(GROUND), [1.0; 2]));
    let line = |lines| Some((lines, Some(EDGE), [1.0; 2]));
    let shaded = |lines| Some((lines, None, [1.0, 0.5]));
    let (all, twelve) = (line(Lines::All), line(Lines::Twelve));
    let corners = line(Lines::Corners);
    let folds = |angle| (angle, line(Lines::From(angle)));

    // ISO 32000-1 Table 308, with the sides of the faces that are drawn and the
    // angle from which an edge between two is an outline.
    let rows = [
        (Style::Solid, 3, own, (45.0, None)),
        (Style::SolidWireframe, 3, own, (45.0, all)),
        // The backs alone, and only the edges of those.
        (Style::SolidWireframe, 2, own, (45.0, all)),
        (Style::Transparent, 3, through, (45.0, None)),
        (Style::Transparent, 1, through, (45.0, None)),
        (Style::TransparentWireframe, 3, through, (45.0, all)),
        (Style::BoundingBox, 1, None, (45.0, twelve)),
        (Style::TransparentBoundingBox, 1, flat(0.4), (45.0, None)),
        (
            Style::TransparentBoundingBoxOutline,
            1,
            flat(0.4),
            (45.0, twelve),
        ),
        (Style::Wireframe, 1, None, (45.0, all)),
        (Style::ShadedWireframe, 3, None, (45.0, shaded(Lines::All))),
        (Style::HiddenWireframe, 3, hiding, (45.0, all)),
        (Style::Vertices, 1, None, (45.0, corners)),
        (
            Style::ShadedVertices,
            3,
            None,
            (45.0, shaded(Lines::Corners)),
        ),
        (Style::Illustration, 3, flat(1.0), folds(45.0)),
        (Style::Illustration, 1, flat(1.0), folds(91.0)),
        (Style::SolidOutline, 3, own, folds(90.0)),
        (Style::SolidOutline, 2, own, folds(120.0)),
        (Style::ShadedIllustration, 3, own, folds(45.0)),
    ];
    let eye = Eye::new([4.0, -6.0, 3.0], [0.4, -0.5, 0.2]);
    for (style, sides, faces, (crease, lines)) in rows {
        // A box is there from both its sides, whichever of the model are.
        let boxes = matches!(
            style,
            Style::BoundingBox
                | Style::TransparentBoundingBox
                | Style::TransparentBoundingBoxOutline
        );
        let scene = parsed(&of_blocks(&BLOCKS, sides, [1.0, 0.5], boxes));
        for (perspective, scale, near) in [(true, 86.0, None), (false, 13.0, Some(6.25))] {
            let mut shot = Shot::new(SIZE, eye.viewpoints()[0]);
            shot.perspective = perspective;
            // The plane is two and a half pixels a unit.
            let [across, down] = SIZE.map(|size| f64::from(size) / 2.0);
            shot.to_pixels = [2.5, 0.0, 0.0, -2.5, across, down];
            shot.scale = scale / 2.5;
            shot.near = near;
            shot.background = GROUND;
            shot.mode = RenderMode::new(style);
            shot.mode.edge_colour = EDGE;
            shot.mode.face_colour = Some(FACE);
            shot.mode.opacity = 0.4;
            shot.mode.crease = crease;
            let mut truth = Truth::new(&BLOCKS, if boxes { 3 } else { sides }, eye, &shot);
            truth.faces = faces;
            truth.lines = lines;
            println!("{style:?}, the sides {sides}, {crease} degrees, {perspective}");
            truth.holds(&drawn(&scene, &shot), 7);
        }
    }
}

/// What an edge is drawn in where nothing else is, and what is behind all.
pub(crate) const EDGE: Vector = [1.0, 0.5, 0.0];
pub(crate) const GROUND: Vector = [0.125, 0.25, 0.375];

/// A camera straight above a place, whose pictures have the first axis to the
/// right and the second up, and one unit of the scene ten pixels long.
pub(crate) fn above([x, y]: [f64; 2], size: [u32; 2], mode: RenderMode) -> Shot {
    let eye = Viewpoint::new(
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, -1.0],
        [x, y, 50.0],
    );
    let mut shot = Shot::new(size, eye);
    shot.perspective = false;
    // Five pixels to a unit of the plane, of which a line has three quarters.
    let [across, down] = size.map(|size| f64::from(size) / 2.0);
    shot.to_pixels = [5.0, 0.0, 0.0, -5.0, across, down];
    shot.scale = 2.0;
    shot.background = GROUND;
    shot.mode = mode;
    shot.mode.edge_colour = EDGE;
    shot
}

#[test]
fn an_outline_is_where_a_surface_ends_or_folds() {
    // A strip four wide, whose pieces go on from one another at these angles
    // from the ground and have these lengths. The last of them lies back over
    // the one before it.
    let pieces: [(f64, f64); 8] = [
        (5.0, 2.0),
        (50.0, 3.0),
        (5.1, 2.0),
        (5.1, 2.0),
        (-60.0, 3.0),
        (-60.0, 3.0),
        (0.0, 3.0),
        (150.0, 2.0),
    ];
    let mut at = [[0.0f64; 2]; 9];
    for (which, (angle, length)) in pieces.into_iter().enumerate() {
        let (s, c) = angle.to_radians().sin_cos();
        let [x, z] = at[which];
        at[which + 1] = [x + c * length, z + s * length];
    }
    let mut mesh = cube("strip", 1.0, &[&["strip"]]);
    mesh.positions.clear();
    mesh.faces.clear();
    // Every face has positions of its own, and one piece goes round the other
    // way.
    let mut piece = |[from, to]: [[f64; 2]; 2], turned: bool| {
        let first = mesh.positions.len() as u32;
        for ([x, z], y) in [
            (from, 0.0),
            (to, 0.0),
            (to, 4.0),
            (from, 0.0),
            (to, 4.0),
            (from, 4.0),
        ] {
            mesh.positions.push([x as f32, y, z as f32]);
        }
        let corners = if turned { [1, 0, 2] } else { [0, 1, 2] };
        mesh.faces.push((corners.map(|own| first + own), 0, 0));
        mesh.faces.push((corners.map(|own| first + 3 + own), 0, 0));
    };
    for which in 0..8 {
        piece([at[which], at[which + 1]], which == 2);
    }
    // One that is there twice, which folds nothing.
    piece([at[3], at[4]], false);
    // And one that stands on the edge between two that lie on one plane.
    let [x, z] = at[5];
    piece([at[5], [x + 0.5, z + 2.0]], false);

    let mut blocks = vec![model("strip", &[("", HERE)], "strip")];
    blocks.extend(mesh.blocks());
    let mut paint = Paint::new("strip", [0.0, 0.0, 1.0]);
    paint.lit = false;
    blocks.extend(paint.blocks());
    let scene = parsed(&blocks);

    // The angle at each of the nine edges across the strip, with 180 where it
    // ends, turns back or has a third face on it, and nought where it is flat.
    let folds = [180.0, 45.0, 44.9, 0.0, 65.1, 180.0, 60.0, 180.0, 180.0];
    // The first fold is one of 45 degrees by angles, and of a little less by the
    // file's numbers, which are rounded.
    for crease in [0.0, 44.0, 45.0, 60.0, 65.2, 180.0] {
        let mut mode = RenderMode::new(RenderStyle::SolidOutline);
        mode.crease = crease;
        let shot = above([8.0, 2.0], [200, 60], mode);
        let picture = drawn(&scene, &shot);
        // The pixel in which a place is.
        let on = |x: f64, y: f64| {
            let [x, y] = [100.0 + (x - 8.0) * 10.0, 30.0 - (y - 2.0) * 10.0];
            picture.pixels[y as usize * 200 + x as usize] == EDGE.map(sixteen)
        };
        for (which, ([x, _], fold)) in at.into_iter().zip(folds).enumerate() {
            // Not where a diagonal runs into it.
            assert_eq!(on(x, 1.5), fold >= crease, "{crease}, at the edge {which}");
        }
        // The two sides of it, and the diagonal across the first piece.
        let [first, second] = [at[0], at[1]].map(|[x, _]| x);
        let middle = (first + second) / 2.0;
        assert!(on(middle, 0.0) && on(middle, 3.99), "{crease}");
        assert_eq!(on(middle, 2.0), crease == 0.0, "{crease}");
    }
}

/// What a line and a point of [`of_sets`] are drawn in.
const LINE: Vector = [1.0, 0.0, 0.0];
const POINT: Vector = [0.0, 1.0, 0.0];

/// A line and three points, and two points at one height, whose box has nothing
/// within.
fn of_sets() -> Vec<Vec<u8>> {
    let set = |name, shader, positions: &[[f32; 3]], lines: &[[u32; 2]]| Set {
        name,
        positions: positions.to_vec(),
        lines: lines.to_vec(),
        shader,
    };
    let sets = [
        set(
            "line",
            "line",
            &[[-3.0, -1.0, 0.0], [1.0, 2.0, 1.0]],
            &[[0, 1]],
        ),
        set(
            "points",
            "point",
            &[[2.0, -2.0, 0.5], [3.0, 0.0, -0.5], [5.0, 1.0, 0.0]],
            &[],
        ),
        set("flat", "point", &[[-3.0, -2.5, 1.0], [0.0, -1.5, 1.0]], &[]),
    ];
    let mut blocks = Vec::new();
    for set in &sets {
        blocks.push(model_from(set.name, &[("", HERE)], set.name, 1));
        blocks.extend(set.blocks());
    }
    for (name, colour) in [("line", LINE), ("point", POINT)] {
        let mut paint = Paint::new(name, colour.map(|part| part as f32));
        paint.lit = false;
        blocks.extend(paint.blocks());
    }
    blocks
}

#[test]
fn line_sets_and_point_sets_are_edges_and_vertices() {
    let scene = parsed(&of_sets());

    use RenderStyle as Style;
    let face = [0.0, 0.0, 1.0];
    // One side of a box, as opaque as a half, and the two one looks through.
    let once = under(GROUND, face, 0.5);
    let seen = under(once, face, 0.5);
    // The middle of the line, and beside its end, where a dot is and no line; the
    // middle of a point; within a corner of the box of each set, where only the
    // box is; inside the points' box; and inside the flat one.
    let places = [
        [-1.0, 0.5],
        [-3.2, -1.2],
        [3.0, 0.0],
        [-2.9, 1.9],
        [2.1, 0.9],
        [2.5, 0.0],
        [-1.5, -2.0],
    ];
    let none = GROUND;
    let own = [LINE, none, POINT, none, none, none, none];
    let edges = [EDGE, none, none, none, none, none, none];
    let rows = [
        (Style::Solid, own),
        (Style::SolidWireframe, own),
        (Style::Transparent, own),
        (Style::TransparentWireframe, own),
        (Style::SolidOutline, own),
        (Style::ShadedIllustration, own),
        (
            Style::Illustration,
            [EDGE, none, EDGE, none, none, none, none],
        ),
        (Style::Wireframe, edges),
        (Style::HiddenWireframe, edges),
        (
            Style::ShadedWireframe,
            [LINE, none, none, none, none, none, none],
        ),
        (Style::Vertices, [none, EDGE, EDGE, none, none, none, none]),
        (
            Style::ShadedVertices,
            [none, LINE, POINT, none, none, none, none],
        ),
        (
            Style::BoundingBox,
            [none, none, none, EDGE, EDGE, none, none],
        ),
        (
            Style::TransparentBoundingBox,
            [seen, none, seen, seen, seen, seen, once],
        ),
        (
            Style::TransparentBoundingBoxOutline,
            [seen, none, seen, EDGE, EDGE, seen, once],
        ),
    ];
    for (style, wanted) in rows {
        let mut mode = RenderMode::new(style);
        mode.face_colour = Some(face);
        // A tenth of a unit is the middle of a pixel.
        let picture = drawn(&scene, &above([1.05, 0.05], [120, 60], mode));
        for ([x, y], wanted) in places.into_iter().zip(wanted) {
            let [column, row] = [60.0 + (x - 1.05) * 10.0, 30.0 - (y - 0.05) * 10.0];
            let found = picture.pixels[row as usize * 120 + column as usize];
            assert_eq!(found, wanted.map(sixteen), "{style:?}, at {x} and {y}");
        }
    }
}

/// A sheet of hills over the origin, `across` squares wide and as long, each cut
/// into two faces, from above: its corners lie anywhere near where a grid has
/// them, so that no edge runs along the picture's rows but by chance.
fn hills(across: u32, width: f32) -> Shaped<'static> {
    let mut noise = Noise(5);
    let mut by = |most: f32| (noise.under(2001) as f32 / 1000.0 - 1.0) * most;
    let step = width / across as f32;
    let mut mesh = cube("hills", 1.0, &[&["hills"]]);
    mesh.positions.clear();
    mesh.faces.clear();
    for row in 0..=across {
        for column in 0..=across {
            let [x, y] = [column, row].map(|at| at as f32 * step - width / 2.0);
            let [x, y] = [x + by(step / 5.0), y + by(step / 5.0)];
            mesh.positions.push([x, y, by(step / 5.0)]);
        }
    }
    for row in 0..across {
        for column in 0..across {
            let at = row * (across + 1) + column;
            let [a, b, c, d] = [at, at + 1, at + across + 2, at + across + 1];
            mesh.faces.push(([a, b, c], 0, 0));
            mesh.faces.push(([a, c, d], 0, 0));
        }
    }
    mesh
}

#[track_caller]
pub(crate) fn near_to(drawn: &[u16; 3], wanted: Vector, by: f64) {
    for (drawn, wanted) in drawn.iter().zip(wanted) {
        let drawn = f64::from(*drawn) / 65535.0;
        assert!((drawn - wanted).abs() < by, "{drawn}, and not {wanted}");
    }
}

/// How many faces each sample of a picture is in, and how near the last of them
/// is there.
fn laid_on(scene: &Scene<'_>, shot: &Shot) -> Vec<(u32, f64)> {
    let [width, height] = shot.size.map(i64::from);
    let mut out = vec![(0, 0.0); (width * height) as usize * SAMPLES];
    let budget = &mut Budget::new();
    let mut picture = drawn(scene, shot);
    let staged = scene.staged(shot, &mut picture, budget).unwrap();
    let Staged { stage, items, .. } = staged.expect("something before the camera");
    for item in items {
        let lay = |piece: Piece| {
            let edges = piece.triangle.edges();
            let [first, last] = piece.triangle.rows();
            for row in first.max(0)..=last.min(height - 1) {
                let [from, to] = edges.span(row, [0, width]);
                for column in 0..width {
                    let covered = edges.covered(column, row);
                    // What is left out of a row has no sample in the triangle.
                    assert!(covered.mask == 0 || (from..to).contains(&column));
                    for sample in 0..SAMPLES {
                        if covered.mask >> sample & 1 == 1 {
                            let at = (row * width + column) as usize * SAMPLES + sample;
                            out[at] = (out[at].0 + 1, edges.near(&covered, sample));
                        }
                    }
                }
            }
            Ok(())
        };
        item.pieces(&stage, lay).unwrap();
    }
    out
}

#[test]
fn neighbours_share_no_sample_and_leave_none() {
    let mesh = hills(12, 30.0);
    let blocks = [vec![model("hills", &[("", HERE)], "hills")], mesh.blocks()];
    let paint = Paint::new("hills", [0.5; 3]).blocks();
    let scene = parsed(&[blocks.concat(), paint.to_vec()].concat());
    // From above and a little aside, so that the sheet fills the picture and
    // more, and is not so far from flat as to hide any of itself.
    let eye = Eye::new([0.5, -1.0, 9.0], [0.25, 0.5, 0.0]);
    let mut shot = Shot::new([53, 41], eye.viewpoints()[0]);
    for perspective in [true, false] {
        shot.perspective = perspective;
        shot.scale = if perspective { 26.5 } else { 3.0 };
        let depth = |near: f64| if perspective { 1.0 / near } else { -near };
        shot.near = None;
        shot.far = None;
        let whole = laid_on(&scene, &shot);
        assert!(whole.iter().all(|(faces, _)| *faces == 1));
        // Between two planes that both cut it, and with a face or more of it
        // beyond them at once.
        shot.near = Some(8.5);
        shot.far = Some(9.75);
        let mut kept = 0;
        for ((faces, _), (_, near)) in laid_on(&scene, &shot).iter().zip(&whole) {
            let beyond = (depth(*near) - 9.125).abs() - 0.625;
            // On the plane itself rounding decides, though not on two faces.
            assert!(*faces <= 1);
            if beyond.abs() > 0.01 {
                assert_eq!(*faces, u32::from(beyond < 0.0), "{beyond}");
            }
            kept += *faces as usize;
        }
        assert!(kept > whole.len() / 10 && kept < whole.len() * 9 / 10);
    }
}

#[test]
fn of_two_faces_in_one_place_the_first_stays() {
    // One face over and over, from each of its corners and both ways round, each
    // time in another colour.
    let mut mesh = cube("same", 1.0, &[&["s0"], &["s1"], &["s2"]]);
    mesh.positions = vec![[-2.1, -1.7, 0.3], [2.3, -1.1, -0.9], [0.2, 1.9, 1.3]];
    let rounds = [[0, 1, 2], [2, 1, 0], [1, 2, 0], [0, 2, 1], [1, 0, 2]];
    let faces = rounds.into_iter().enumerate();
    mesh.faces = faces
        .map(|(at, round)| (round, 0, at.min(2) as u32))
        .collect();
    let mut blocks = vec![model("same", &[("", HERE)], "same")];
    blocks.extend(mesh.blocks());
    let colours = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    for (name, colour) in ["s0", "s1", "s2"].into_iter().zip(colours) {
        let mut paint = Paint::new(name, colour);
        paint.lit = false;
        blocks.extend(paint.blocks());
    }
    let scene = parsed(&blocks);
    let eye = Eye::new([0.7, -3.1, 1.9], [0.1, 0.2, 0.3]);
    let mut shot = Shot::new([64, 64], eye.viewpoints()[0]);
    // Whole, and without any of its corners.
    for (near, far) in [(None, None), (Some(2.55), Some(4.0))] {
        shot.near = near;
        shot.far = far;
        shot.background = [1.0, 0.0, 0.0];
        let picture = drawn(&scene, &shot);
        assert!(picture.pixels.iter().all(|pixel| *pixel == [65535, 0, 0]));
        shot.background = [0.0; 3];
        let picture = drawn(&scene, &shot);
        let red = picture.pixels.iter().filter(|pixel| pixel[0] == 65535);
        let red = red.count();
        assert!(red > 200, "{red}");

        // And seen through, the first is over the others: half red, a quarter
        // green, and blue three times over a last eighth of white.
        let mut through = shot.clone();
        through.mode = RenderMode::new(RenderStyle::Transparent);
        through.background = [1.0; 3];
        let last = 1.0 / 32.0;
        let wanted = [0.5 + last, 0.25 + last, 0.25].map(|part: f64| (part * 65535.0) as i32);
        let seen = drawn(&scene, &through);
        let seen = seen.pixels.iter().filter(|pixel| {
            let mut parts = pixel.iter().zip(wanted);
            parts.all(|(part, wanted)| (i32::from(*part) - wanted).abs() <= 1)
        });
        assert_eq!(seen.count(), red);
    }
}

#[test]
fn a_picture_is_never_a_mirror_image() {
    // Something on each of a scene's axes, red on the first, green on the second
    // and blue on the third, and views of them from where all three run
    // outwards. Axes that follow the right hand go round against the clock
    // there, and no turn of the camera makes them go the other way.
    let node = |sign: f64, eye: &Eye| {
        let [x, y, z] = [
            eye.right.map(|part| part * sign),
            eye.up,
            eye.forward.map(|part| -part),
        ];
        let axes = [x, y, z, eye.from].map(|axis| axis.map(|part| part as f32));
        let mut matrix = HERE;
        for (column, axis) in axes.iter().enumerate() {
            matrix[column * 4..column * 4 + 3].copy_from_slice(axis);
        }
        matrix
    };
    let eye = Eye::new([7.0, 8.0, 6.0], [0.0; 3]);
    let mut blocks = vec![
        view("seen", &[("", node(1.0, &eye))]),
        view("turned", &[("", node(-1.0, &eye))]),
    ];
    let marks = [
        ("x", [2.0, 0.0, 0.0]),
        ("y", [0.0, 2.0, 0.0]),
        ("z", [0.0, 0.0, 2.0]),
    ];
    for (axis, (name, at)) in marks.into_iter().enumerate() {
        blocks.push(model(name, &[("", moved(at))], name));
        blocks.extend(cube(name, 0.5, &[&[name]]).blocks());
        let colour = std::array::from_fn(|own| if own == axis { 1.0 } else { 0.0 });
        let mut paint = Paint::new(name, colour);
        paint.lit = false;
        blocks.extend(paint.blocks());
    }
    let scene = parsed(&blocks);
    let nodes = scene.instances().places.into_iter().filter_map(|place| {
        let (_, node) = scene.nodes.at(place.node)?;
        let sees = matches!(node.content, Content::View { .. });
        sees.then(|| Viewpoint::of_node(&place.to_world))
    });
    let views: Vec<Viewpoint> = eye.viewpoints().into_iter().chain(nodes).collect();
    assert_eq!(views.len(), 4);
    for viewpoint in views {
        for perspective in [true, false] {
            let mut shot = Shot::new([80, 80], viewpoint);
            shot.perspective = perspective;
            shot.scale = if perspective { 80.0 } else { 8.0 };
            shot.background = [0.0; 3];
            let picture = drawn(&scene, &shot);
            // The middle of what there is of each colour, the picture's y up.
            let middle = |axis: usize| {
                let mut sums = [0.0; 3];
                for (pixel, colour) in picture.pixels.iter().enumerate() {
                    let much = f64::from(colour[axis]);
                    sums[0] += much * (pixel % 80) as f64;
                    sums[1] -= much * (pixel / 80) as f64;
                    sums[2] += much;
                }
                assert!(sums[2] > 0.0);
                [sums[0] / sums[2], sums[1] / sums[2]]
            };
            let [x, y, z] = [middle(0), middle(1), middle(2)];
            let round = (y[0] - x[0]) * (z[1] - x[1]) - (y[1] - x[1]) * (z[0] - x[0]);
            assert!(round > 100.0, "{round}");
            // The third axis is up.
            assert!(z[1] > x[1] && z[1] > y[1]);
        }
    }
}

#[test]
fn a_corners_colour_goes_with_the_face_and_not_with_the_picture() {
    // A floor that runs away from the eye, whose colour says where on it one is:
    // red to the right and green away, where it is also less opaque. Cut by the
    // picture's sides and by a plane before the eye it is what it was. Beneath it
    // is another, which hides whatever is behind that.
    let mut mesh = cube("floor", 1.0, &[&["floor"]]);
    mesh.positions = [[0.0, 0.0], [8.0, 0.0], [8.0, 16.0], [0.0, 16.0]]
        .map(|[x, y]| [x, y, 0.0])
        .to_vec();
    mesh.colours = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]
        .map(|[r, g]| [r, g, 0.25, 1.0 - g / 2.0])
        .to_vec();
    mesh.faces = vec![([0, 1, 2], 0, 0), ([0, 2, 3], 0, 0)];
    let mut blocks = vec![model("floor", &[("", HERE)], "floor")];
    blocks.extend(mesh.blocks());
    let mut paint = Paint::new("floor", [0.0; 3]);
    paint.lit = false;
    paint.by_corner = true;
    blocks.extend(paint.blocks());
    let alone = parsed(&blocks);
    let mut below = cube("below", 1.0, &[&["below"]]);
    below.positions = [[-20.0, -20.0], [30.0, -20.0], [30.0, 60.0], [-20.0, 60.0]]
        .map(|[x, y]| [x, y, -1.0])
        .to_vec();
    below.faces = mesh.faces.clone();
    blocks.push(model("below", &[("", HERE)], "below"));
    blocks.extend(below.blocks());
    let mut paint = Paint::new("below", BELOW.map(|part| part as f32));
    paint.lit = false;
    blocks.extend(paint.blocks());
    let scene = parsed(&blocks);

    const BELOW: Vector = [0.0, 1.0, 1.0];
    let eye = Eye::new([3.0, -1.0, 2.0], [4.0, 5.0, 0.0]);
    let mut shot = Shot::new([90, 60], eye.viewpoints()[0]);
    for (perspective, scale) in [(true, 60.0), (false, 9.0)] {
        for near in [None, Some(3.0)] {
            shot.perspective = perspective;
            shot.scale = scale;
            shot.near = near;
            let picture = drawn(&scene, &shot);
            // What a place on the floor looks like.
            let there = |at: Vector| {
                let [x, y] = [at[0] / 8.0, at[1] / 16.0];
                under(BELOW, [x, y, 0.25], 1.0 - y / 2.0)
            };
            // Where on the floor a place of the picture is, and how far away.
            let on_floor = |x: f64, y: f64| {
                let [x, y] = [(x - 45.0) / scale, (30.0 - y) / scale];
                let off = plus(plus([0.0; 3], eye.right, x), eye.up, y);
                let (from, along) = if perspective {
                    (eye.from, plus(off, eye.forward, 1.0))
                } else {
                    (plus(eye.from, off, 1.0), eye.forward)
                };
                let far = -from[2] / along[2];
                (far > near.unwrap_or(0.0)).then(|| plus(from, along, far))
            };
            let mut whole = 0;
            for (pixel, colour) in picture.pixels.iter().enumerate() {
                // A pixel all of one face has its colour in the pixel's middle.
                let [x, y] = [pixel % 90, pixel / 90].map(|at| at as f64);
                let ends = [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0], [1.0, 1.0]];
                let face = |[right, below]: [f64; 2]| {
                    let [x, y, _] = on_floor(x + right, y + below)?;
                    let inside = x > 0.0 && x < 8.0 && y > 0.0 && y < 16.0;
                    inside.then_some(2.0 * x > y)
                };
                let one = face(ends[0]);
                let at = on_floor(x + 0.5, y + 0.5);
                let (Some(at), true) = (
                    at,
                    one.is_some() && ends.iter().all(|end| face(*end) == one),
                ) else {
                    continue;
                };
                whole += 1;
                near_to(colour, there(at), 0.0005);
            }
            assert!(whole > 500, "{whole}");

            // So has an edge of it, here the left one.
            let mut edges = shot.clone();
            edges.mode = RenderMode::new(RenderStyle::ShadedWireframe);
            edges.background = BELOW;
            let picture = drawn(&alone, &edges);
            let mut along = 0;
            for step in 0..160 {
                let at = [0.0, f64::from(step) / 10.0, 0.0];
                let to = plus(at, eye.from, -1.0);
                let far = dot(&to, &eye.forward);
                if far < near.unwrap_or(0.0) + 0.1 {
                    continue;
                }
                let far = if perspective { far } else { 1.0 };
                let x = 45.0 + dot(&to, &eye.right) / far * scale;
                let y = 30.0 - dot(&to, &eye.up) / far * scale;
                // A pixel in whose middle the line has its own.
                let off = [x, y].map(|part| (part.fract() - 0.5).abs());
                if x < 0.0 || y < 0.0 || x >= 90.0 || y >= 60.0 || off[0].max(off[1]) > 0.2 {
                    continue;
                }
                along += 1;
                let colour = &picture.pixels[y as usize * 90 + x as usize];
                // Its own colour, as much as the pixel has of it.
                let there = there(at);
                let part = (f64::from(colour[2]) / 65535.0 - 1.0) / (there[2] - 1.0);
                assert!(part > 0.6, "{part}");
                near_to(colour, under(BELOW, there, part), 0.02);
            }
            assert!(along > 5, "{along}");
        }
    }
}

#[test]
fn a_picture_is_the_same_however_much_is_drawn_at_once() {
    let scene = scene(&BLOCKS, 3);
    let eye = Eye::new([4.0, -6.0, 3.0], [0.4, -0.5, 0.2]);
    let mut shot = Shot::new(SIZE, eye.viewpoints()[0]);
    shot.near = Some(6.5);
    // Lines and dots go over from one band into the next.
    let modes = [
        RenderStyle::Solid,
        RenderStyle::TransparentWireframe,
        RenderStyle::SolidOutline,
        RenderStyle::Vertices,
    ];
    for style in modes {
        shot.mode = RenderMode::new(style);
        let whole = drawn(&scene, &shot);
        for band in [0, 300, 1000] {
            let picture = scene.draw_by(&shot, band, &mut Budget::new());
            assert_eq!(picture, Ok(whole.clone()), "{style:?}, {band}");
        }
    }
}

#[test]
fn what_does_not_fit_at_once_is_drawn_in_halves() {
    let scene = scene(&BLOCKS, 3);
    let eye = Eye::new([4.0, -6.0, 3.0], [0.4, -0.5, 0.2]);
    let mut shot = Shot::new(SIZE, eye.viewpoints()[0]);
    shot.mode = RenderMode::new(RenderStyle::TransparentWireframe);
    let mut budget = Budget::new();
    let whole = scene.draw(&shot, &mut budget).expect("draws");
    let taken = MAX_DRAWN_SAMPLES - budget.samples();

    let (mut refused, mut halved, mut at_once) = (0, 0, 0);
    for bytes in (1..40).map(|step| step * 50_000) {
        let mut budget = Budget::of(bytes, u64::MAX);
        match scene.draw(&shot, &mut budget) {
            Ok(picture) => {
                assert_eq!(picture, whole, "{bytes}");
                // What is begun and does not fit is begun again.
                let own = MAX_DRAWN_SAMPLES - budget.samples();
                *(if own > taken {
                    &mut halved
                } else {
                    &mut at_once
                }) += 1;
            }
            Err(why) => {
                assert_eq!((why, budget.bytes()), (Refused::TooLarge, bytes));
                refused += 1;
            }
        }
    }
    assert!(
        refused > 0 && halved > 0 && at_once > 0,
        "{refused}, {halved}, {at_once}"
    );
}

#[test]
fn what_has_no_shader_or_no_side_to_be_seen_is_in_no_mode() {
    use RenderStyle as Style;
    let boxes = [
        Style::BoundingBox,
        Style::TransparentBoundingBox,
        Style::TransparentBoundingBoxOutline,
    ];
    let others = [
        Style::Solid,
        Style::Transparent,
        Style::Wireframe,
        Style::ShadedWireframe,
        Style::HiddenWireframe,
        Style::Vertices,
        Style::ShadedVertices,
        Style::Illustration,
        Style::SolidOutline,
        Style::ShadedIllustration,
    ];
    // A model neither side of which is drawn, and one whose only part has an
    // empty list of shaders. That one has a box all the same.
    for (sides, parts) in [(0, &[&["paint"][..]]), (3, &[&[][..]])] {
        let mut blocks = vec![model_from("cube", &[("", HERE)], "cube", sides)];
        blocks.extend(cube("cube", 2.0, parts).blocks());
        blocks.extend(Paint::new("paint", [1.0; 3]).blocks());
        let scene = parsed(&blocks);
        for style in boxes.into_iter().chain(others) {
            let mut mode = RenderMode::new(style);
            mode.face_colour = Some([1.0; 3]);
            let picture = drawn(&scene, &above([0.0, 0.0], [40, 40], mode));
            let ground = GROUND.map(sixteen);
            let empty = picture.pixels.iter().all(|pixel| *pixel == ground);
            assert_eq!(empty, sides == 0 || !boxes.contains(&style), "{style:?}");
        }
    }
}

#[test]
fn a_picture_of_nothing_is_its_background() {
    let scene = scene(&BLOCKS, 3);
    let eye = Eye::new([4.0, -6.0, 3.0], [0.4, -0.5, 0.2]);
    let away = Eye::new([4.0, -6.0, 3.0], [8.0, -12.0, 6.0]);
    let [flat, spoilt] = [[0.0; 3], [f64::NAN, 0.0, 1.0]]
        .map(|up| Viewpoint::new(eye.right, up, eye.forward, eye.from));
    let mut shot = Shot::new([9, 7], away.viewpoints()[0]);
    shot.mode = RenderMode::new(RenderStyle::SolidWireframe);
    shot.background = [1.0, 0.5, 0.0];
    let nothing = vec![[65535, 32768, 0]; 63];
    assert_eq!(drawn(&scene, &shot).pixels, nothing);
    // Nor does a camera see anything that has no height, or is nowhere, or
    // whose picture is no size at all.
    for viewpoint in [flat, spoilt] {
        shot.viewpoint = viewpoint;
        assert_eq!(drawn(&scene, &shot).pixels, nothing);
    }
    shot.viewpoint = eye.viewpoints()[0];
    for scale in [0.0, f64::NAN, f64::INFINITY] {
        shot.scale = scale;
        assert_eq!(drawn(&scene, &shot).pixels, nothing, "{scale}");
    }
    shot.scale = 1.0;
    // Nor is there any where the whole plane falls on a line.
    let to_pixels = shot.to_pixels;
    shot.to_pixels = [1.0, 1.0, 2.0, 2.0, 4.5, 3.5];
    assert_eq!(drawn(&scene, &shot).pixels, nothing);
    shot.to_pixels = to_pixels;
    for spoilt in [f64::NAN, f64::INFINITY] {
        shot.to_pixels[4] = spoilt;
        assert_eq!(drawn(&scene, &shot).pixels, nothing, "{spoilt}");
    }
    for size in [[0, 7], [9, 0], [0, 0]] {
        shot = Shot::new(size, eye.viewpoints()[0]);
        assert!(drawn(&scene, &shot).pixels.is_empty());
    }
}

#[test]
fn a_picture_stops_at_its_ceilings() {
    let scene = scene(&BLOCKS, 3);
    let eye = Eye::new([4.0, -6.0, 3.0], [0.4, -0.5, 0.2]);
    let shot = Shot::new(SIZE, eye.viewpoints()[0]);
    let mut budget = Budget::new();
    let whole = scene.draw(&shot, &mut budget).expect("draws");
    // Only the picture is still held.
    let held = size_of_val(&whole.pixels[..]) as u64;
    assert_eq!(budget.bytes(), Budget::new().bytes() - held);

    // The samples it takes are enough, and one fewer are not.
    let taken = MAX_DRAWN_SAMPLES - budget.samples();
    assert!(taken > 63 * 47 * 16);
    let of = |samples| Budget::new().drawing(samples);
    assert_eq!(scene.draw(&shot, &mut of(taken)), Ok(whole.clone()));
    for samples in [0, 1000, taken - 1] {
        let refused = scene.draw(&shot, &mut of(samples));
        assert_eq!(refused, Err(Refused::TooLong), "{samples}");
    }
    // Neither the pixels nor the samples, nor what is laid on them, is had for
    // nothing.
    for bytes in [0, held, held + 63 * 47 * 16 * 12] {
        let mut budget = Budget::of(bytes, u64::MAX);
        let refused = scene.draw(&shot, &mut budget);
        assert_eq!(refused, Err(Refused::TooLarge), "{bytes}");
        assert_eq!(budget.bytes(), bytes);
    }
    let mut wide = shot.clone();
    wide.size = [65_537, 1];
    let refused = scene.draw(&wide, &mut Budget::new());
    assert_eq!(refused, Err(Refused::TooLarge));

    // Nor are the parts a model states, whether or not it has a face of each.
    let mut scene = scene;
    let model = scene.models.find_mut(SHADERS[0][0]).expect("a model");
    model.geometry.parts.resize(1 << 20, Part::default());
    let refused = scene.draw(&shot, &mut of(taken + (1 << 20) - 100));
    assert_eq!(refused, Err(Refused::TooLong));
    let refused = scene.draw(&shot, &mut Budget::of(1 << 24, u64::MAX));
    assert_eq!(refused, Err(Refused::TooLarge));
    assert_eq!(drawn(&scene, &shot), whole);
}
