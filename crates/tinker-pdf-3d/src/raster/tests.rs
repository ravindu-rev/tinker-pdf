//! Pictures held to what the formulas of the standards put where: a scene of
//! boxes is looked at by the test's own rays, one through each sample.

use super::*;
use crate::budget::MAX_DRAWN_SAMPLES;
use crate::scene::Content;
use crate::write::Noise;

#[path = "../../tests/support/mod.rs"]
mod support;
use support::{cube, file, model, model_from, moved as laid, view, Matrix, Paint, HERE};

type Vector = [f64; 3];

fn plus(a: Vector, b: Vector, times: f64) -> Vector {
    std::array::from_fn(|axis| a[axis] + b[axis] * times)
}

fn sized(a: Vector) -> Vector {
    let length = dot(&a, &a).sqrt();
    a.map(|part| part / length)
}

/// A camera at `from` that looks at `to`, with the third axis of the world up
/// the picture. What is to its right is what a person there has to the right.
#[derive(Clone, Copy, Debug)]
struct Eye {
    from: Vector,
    right: Vector,
    up: Vector,
    forward: Vector,
}

impl Eye {
    fn new(from: Vector, to: Vector) -> Eye {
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
    fn viewpoints(&self) -> [Viewpoint; 2] {
        let left = self.right.map(|part| -part);
        [left, self.right].map(|side| Viewpoint::new(side, self.up, self.forward, self.from))
    }
}

/// A box as long as two along each of its axes, which a node turns by the angle
/// whose cosine is `turn[0]` and whose sine is `turn[1]` about its third axis,
/// makes `size` times as large and puts somewhere.
#[derive(Clone, Copy, Debug)]
struct Block {
    turn: [f64; 2],
    size: f64,
    at: Vector,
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

    /// Where a ray meets it: how far along it goes in and through which side, and
    /// the same for where it comes out. A side is told as the writer's cube
    /// numbers it, two for each axis, the lower first.
    fn met(&self, from: Vector, along: Vector) -> Option<[(f64, usize); 2]> {
        let [c, s] = self.turn;
        let own = |v: Vector| {
            [v[0] * c + v[1] * s, v[1] * c - v[0] * s, v[2]].map(|part| part / self.size)
        };
        let (from, along) = (own(plus(from, self.at, -1.0)), own(along));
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
}

/// What a picture is taken of and how, as the test knows it.
struct Set<'s> {
    blocks: &'s [Block],
    /// Whether the front and the back of the blocks' sides are drawn.
    sides: [bool; 2],
    eye: Eye,
    shot: Shot,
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
fn scene(blocks: &[Block], sides: u32) -> Scene<'static> {
    parsed(&of_blocks(blocks, sides))
}

fn of_blocks(blocks: &[Block], sides: u32) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    for (block, shaders) in blocks.iter().zip(SHADERS) {
        let name = shaders[0];
        out.push(model_from(name, &[("", block.matrix())], name, sides));
        let parts = shaders.each_ref().map(std::slice::from_ref);
        let mut mesh = cube(name, 2.0, &parts);
        for face in &mut mesh.faces {
            face.2 = face.1;
        }
        out.extend(mesh.blocks());
    }
    for (block, shaders) in SHADERS.iter().enumerate() {
        for (side, name) in shaders.iter().enumerate() {
            let colour = colour(block, side).map(|part| part as f32);
            out.extend(Paint::new(name, colour).blocks());
        }
    }
    out
}

/// Files whose pictures have something in them, for the fuzz target.
pub(crate) fn seeds() -> Vec<(&'static str, Vec<u8>)> {
    let mut boxes = of_blocks(&BLOCKS, 1);
    // Up its third axis, from where both can be seen.
    boxes.push(view("from-above", &[("", laid([0.5, -0.5, 8.0]))]));
    vec![("seen-boxes", file(&boxes))]
}

#[track_caller]
fn parsed(blocks: &[Vec<u8>]) -> Scene<'static> {
    let file = file(blocks);
    let scene = Scene::parse(&file).expect("a file").into_owned();
    assert_eq!(scene.warnings, []);
    scene
}

fn drawn(scene: &Scene<'_>, shot: &Shot) -> Picture {
    let picture = scene.draw(shot, &mut Budget::new()).expect("draws");
    assert_eq!(picture.lost, []);
    assert_eq!(picture.size, shot.size);
    picture
}

impl Set<'_> {
    /// The colour a ray through a place on the picture finds, and nothing where
    /// it meets nothing. The place is in pixels.
    fn found(&self, [x, y]: [f64; 2]) -> Option<Vector> {
        let shot = &self.shot;
        let [across, down] = shot.size.map(|size| f64::from(size) / 2.0);
        let [x, y] = [(x - across) / shot.scale, (down - y) / shot.scale];
        let Eye {
            from,
            right,
            up,
            forward,
        } = self.eye;
        let off = plus(plus([0.0; 3], right, x), up, y);
        // How far along the ray something is, is how far from the eye's plane.
        let (from, along) = if shot.perspective {
            (from, plus(off, forward, 1.0))
        } else {
            (plus(from, off, 1.0), forward)
        };
        let [near, far] = [shot.near.unwrap_or(0.0), shot.far.unwrap_or(f64::INFINITY)];
        let mut nearest = (f64::INFINITY, None);
        for (which, block) in self.blocks.iter().enumerate() {
            let Some(ends) = block.met(from, along) else {
                continue;
            };
            for ((at, side), drawn) in ends.into_iter().zip(self.sides) {
                if drawn && at > near && at < far && at < nearest.0 {
                    nearest = (at, Some(colour(which, side)));
                }
            }
        }
        nearest.1
    }

    /// Holds the scene's picture to the rays, pixel by pixel, wherever none of
    /// its samples is so near an edge that rounding a corner may move it over.
    #[track_caller]
    fn holds(&self, picture: &Picture) {
        let [width, height] = self.shot.size;
        let mut mixed = 0;
        let mut left_out = 0;
        for (pixel, drawn) in picture.pixels.iter().enumerate() {
            let corner = [pixel % width as usize, pixel / width as usize].map(|at| at as f64);
            let mut sum = [0.0; 3];
            let mut first = None;
            let (mut sure, mut one) = (true, true);
            for sample in 0..16 {
                let at = [sample % 4, sample / 4].map(|step| (2 * step + 1) as f64 / 8.0);
                let at = [corner[0] + at[0], corner[1] + at[1]];
                let seen = self.found(at);
                for turn in [[1.0, 0.0], [-1.0, 0.0], [0.0, 1.0], [0.0, -1.0]] {
                    let beside = [at[0] + turn[0] / 64.0, at[1] + turn[1] / 64.0];
                    sure &= self.found(beside) == seen;
                }
                one &= *first.get_or_insert(seen) == seen;
                let colour = seen.unwrap_or(self.shot.background);
                for (sum, part) in sum.iter_mut().zip(colour) {
                    *sum += part;
                }
            }
            if !sure {
                left_out += 1;
                continue;
            }
            mixed += usize::from(!one);
            let wanted = sum.map(|sum| (sum / 16.0 * 65535.0).round() as i32);
            for (drawn, wanted) in drawn.iter().zip(wanted) {
                let far = (i32::from(*drawn) - wanted).abs();
                assert!(far <= 1, "at {corner:?}: {drawn}, and not {wanted}");
            }
        }
        // There is something to see, edges among it, and little of it unsure.
        assert!(mixed > 50, "{mixed} pixels lie on an edge");
        let all = (width * height) as usize;
        assert!(left_out < all / 20, "{left_out} of {all} pixels are unsure");
    }
}

/// Two boxes, the second of which runs into the first.
const BLOCKS: [Block; 2] = [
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

const SIZE: [u32; 2] = [63, 47];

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
        let set = Set {
            blocks: &BLOCKS,
            sides: [sides & 1 == 1, sides & 2 == 2],
            eye,
            shot: shot.clone(),
        };
        set.holds(&picture);
        // Whichever way along its first axis the camera is written.
        shot.viewpoint = other;
        assert_eq!(drawn(&scene, &shot), picture);
    }
}

/// A sheet of hills over the origin, `across` squares wide and as long, each cut
/// into two faces, from above: its corners lie anywhere near where a grid has
/// them, so that no edge runs along the picture's rows but by chance.
fn hills(across: u32, width: f32) -> support::Mesh<'static> {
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

/// How many faces each sample of a picture is in, and how near the last of them
/// is there.
fn laid_on(scene: &Scene<'_>, shot: &Shot) -> Vec<(u32, f64)> {
    let [width, height] = shot.size.map(i64::from);
    let mut out = vec![(0, 0.0); (width * height) as usize * SAMPLES];
    let budget = &mut Budget::new();
    let mut picture = drawn(scene, shot);
    let staged = scene.staged(shot, &mut picture, budget).unwrap();
    let (stage, items) = staged.expect("something before the camera");
    let mut seen = Vec::new();
    for item in items {
        item.seen(&stage, &mut seen);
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
        item.pieces(&stage, &seen, lay).unwrap();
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
        blocks.extend(Paint::new(name, colour).blocks());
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
        blocks.push(model(name, &[("", laid(at))], name));
        blocks.extend(cube(name, 0.5, &[&[name]]).blocks());
        let colour = std::array::from_fn(|own| if own == axis { 1.0 } else { 0.0 });
        blocks.extend(Paint::new(name, colour).blocks());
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
    // red to the right and green away. Cut by the picture's sides and by a plane
    // before the eye it is what it was.
    let mut mesh = cube("floor", 1.0, &[&["floor"]]);
    mesh.positions = [[0.0, 0.0], [8.0, 0.0], [8.0, 16.0], [0.0, 16.0]]
        .map(|[x, y]| [x, y, 0.0])
        .to_vec();
    mesh.colours = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]
        .map(|[r, g]| [r, g, 0.25, 1.0])
        .to_vec();
    mesh.faces = vec![([0, 1, 2], 0, 0), ([0, 2, 3], 0, 0)];
    let mut blocks = vec![model("floor", &[("", HERE)], "floor")];
    blocks.extend(mesh.blocks());
    let mut paint = Paint::new("floor", [0.0; 3]);
    paint.by_corner = true;
    blocks.extend(paint.blocks());
    let scene = parsed(&blocks);

    let eye = Eye::new([3.0, -1.0, 2.0], [4.0, 5.0, 0.0]);
    let mut shot = Shot::new([90, 60], eye.viewpoints()[0]);
    for (perspective, scale) in [(true, 60.0), (false, 9.0)] {
        for near in [None, Some(3.0)] {
            shot.perspective = perspective;
            shot.scale = scale;
            shot.near = near;
            let picture = drawn(&scene, &shot);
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
                let wanted = [at[0] / 8.0, at[1] / 16.0, 0.25];
                for (drawn, wanted) in colour.iter().zip(wanted) {
                    let drawn = f64::from(*drawn) / 65535.0;
                    assert!((drawn - wanted).abs() < 0.0005, "{drawn}, and not {wanted}");
                }
            }
            assert!(whole > 500, "{whole}");
        }
    }
}

#[test]
fn a_picture_is_the_same_however_much_is_drawn_at_once() {
    let scene = scene(&BLOCKS, 3);
    let eye = Eye::new([4.0, -6.0, 3.0], [0.4, -0.5, 0.2]);
    let mut shot = Shot::new(SIZE, eye.viewpoints()[0]);
    shot.near = Some(6.5);
    let whole = drawn(&scene, &shot);
    for band in [0, 1, 300, 1000, 1 << 13] {
        let picture = scene.draw_by(&shot, band, &mut Budget::new());
        assert_eq!(picture, Ok(whole.clone()), "{band}");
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
    let mut wide = shot;
    wide.size = [65_537, 1];
    let refused = scene.draw(&wide, &mut Budget::new());
    assert_eq!(refused, Err(Refused::TooLarge));
}
