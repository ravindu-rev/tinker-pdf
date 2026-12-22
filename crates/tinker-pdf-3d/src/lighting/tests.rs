//! Surfaces in the light, held to what the two standards say of it: each place
//! of a picture is worked out from where the test knows it to be, which way it
//! faces and what shines there.

use super::*;
use crate::mode::{RenderMode, RenderStyle};
use crate::raster::tests::support::{
    group, model, model_from, moved, sheet, Light as Shining, Matrix, Mesh, Paint, Set, HERE,
};
use crate::raster::tests::{above, drawn, near_to, parsed, plus, sized, under, Eye as Camera};
use crate::raster::tests::{Vector, GROUND};
use crate::raster::{cross, Picture};
use crate::scene::{Name, View};

/// ISO 32000-1 Table 310: every scheme's lights as the table has them, the
/// colour and then the direction of each, and its ambient term.
const TABLE_310: [(LightingScheme, &str, &str); 11] = [
    (LightingScheme::Unlit, "", "0"),
    (
        LightingScheme::White,
        "0.38, 0.38, 0.45 > < -2.0, -1.5, -0.5
         0.6, 0.6, 0.67 > < 2.0, 1.1, -2.5
         0.5, 0.5, 0.57 > < -0.5, 0.0, 2.0",
        "0",
    ),
    (
        LightingScheme::Day,
        "0.5, 0.5, 0.5 > < -2.0, -1.5, -.5
         0.8, 0.8, 0.9 > < 2.0, 1.1, -2.5
         0.9, 0.9, 0.9 > < 0.02, 0.01, 2.0",
        "0",
    ),
    (
        LightingScheme::Night,
        "1, .75, .39 > < -2.0, -1.5, -0.5
         0.31, 0.47, 0.55 > < 2.0, 1.1, -2.5
         .5, .5, 1.0 > < 0.0, 0.0, 2.0",
        "0",
    ),
    (
        LightingScheme::Hard,
        "0.5, 0.5, 0.5 > < -1.5, -1.5, -1.5
         0.8, 0.8, 0.9 > < 1.5, 1.5, -1.5
         0.9, 0.9, 0.9 > < -0.5, 0, 2.0",
        "0.5",
    ),
    (
        LightingScheme::Primary,
        "1, 0.2, 0.5 > < -2, -1.5, -0.5
         0.2, 1.0, 0.5 > < 2.0, 1.1, -2.5
         0, 0, 1 > < 0.0, 0.0, 2.0",
        "0",
    ),
    (
        LightingScheme::Blue,
        "0.4, 0.4, 0.7 > < -2.0, -1.5, -0.5
         0.75, 0.75, 0.95 > < 2.0, 1.1, -2.5
         0.7, 0.7, 0.95 > < 0.0, 0.0, 2.0",
        "0",
    ),
    (
        LightingScheme::Red,
        "0.8, 0.3, 0.4 > < -2.0, -1.5, -0.5
         0.95, 0.5, 0.7 > < 2.0, 1.1, -2.5
         0.95, 0.4, 0.5 > < 0.0, 0.0, 2.0",
        "0",
    ),
    (
        LightingScheme::Cube,
        ".4, .4, .4 > < 1.0, 0.01, 0.01
         .4, .4, .4 > < 0.01, 1.0, 0.01
         .4, .4, .4 > < 0.01, 0.01, 1.0
         .4, .4, .4 > < -1.0, 0.01, 0.01
         .4, .4, .4 > < 0.01, -1.0, 0.01
         .4, .4, .4 > < 0.01, 0.01, -1.0",
        "0",
    ),
    (
        LightingScheme::Cad,
        "0.72, 0.72, 0.81 > < 0.0, 0.0, 0.0
         0.2, 0.2, 0.2 > < -2.0, -1.5, -0.5
         0.32, 0.32, 0.32 > < 2.0, 1.1, -2.5
         0.36, 0.36, 0.36 > < 0.04, 0.01, 2.0",
        "0",
    ),
    (
        LightingScheme::Headlamp,
        "0.8, 0.8, 0.9 > < 0.0, 0.0, 0.0",
        "0.1",
    ),
];

/// The three numbers of a colour or a direction of the table.
fn three(text: &str) -> Vector {
    let parts = text.split(',').map(|part| part.trim().parse().unwrap());
    parts.collect::<Vec<f64>>().try_into().unwrap()
}

/// What a surface is made of: its ambient, its diffuse, its specular and its
/// emissive colour, and how reflecting it is.
#[derive(Clone, Copy)]
struct Stuff {
    ambient: Vector,
    diffuse: Vector,
    specular: Vector,
    emissive: Vector,
    reflectivity: f64,
}

const STUFF: Stuff = Stuff {
    ambient: [0.5, 0.25, 0.125],
    diffuse: [0.5, 0.375, 0.25],
    specular: [0.25, 0.5, 0.375],
    emissive: [0.0625, 0.0, 0.125],
    reflectivity: 0.125,
};

impl Stuff {
    fn paint(self, name: &str) -> Paint<'_> {
        let four = [self.ambient, self.diffuse, self.specular, self.emissive];
        let [ambient, diffuse, specular, emissive] = four.map(|colour| colour.map(|c| c as f32));
        Paint {
            ambient,
            specular,
            emissive,
            reflectivity: self.reflectivity as f32,
            ..Paint::new(name, diffuse)
        }
    }

    /// Its colour at a place that faces one way, seen from another, with this
    /// much light from everywhere and these others: the colour of each there, the
    /// way to it and whether it makes highlights. A highlight goes by the angle
    /// between where the surface faces and what is halfway between the light and
    /// the eye, to a power of 128 times the reflectivity.
    fn seen(
        &self,
        faces: Vector,
        toward: Vector,
        everywhere: Vector,
        lights: &[(Vector, Vector, bool)],
    ) -> Vector {
        std::array::from_fn(|c| {
            let mut sum = self.emissive[c] + self.ambient[c] * everywhere[c];
            for (colour, way, shines) in lights {
                let angle = dot(&faces, way);
                if angle > 0.0 {
                    let half = sized(plus(*way, toward, 1.0));
                    let shine = dot(&faces, &half).max(0.0).powf(128.0 * self.reflectivity);
                    let shine = if *shines { shine } else { 0.0 };
                    sum += colour[c] * (self.diffuse[c] * angle + self.specular[c] * shine);
                }
            }
            sum.clamp(0.0, 1.0)
        })
    }
}

/// How far a colour may be off: a corner is rounded to a 256th of a pixel, which
/// moves what a pixel shows by as much.
const CLOSE: f64 = 0.002;

/// A plane, by a place on it and which way it faces.
#[derive(Clone, Copy)]
struct Plane {
    at: Vector,
    faces: Vector,
}

const FLOOR: Plane = Plane {
    at: [0.0; 3],
    faces: [0.0, 0.0, 1.0],
};

impl Plane {
    /// The place on it that each pixel of a picture has in its middle, with the
    /// way from there to the eye and the pixel's colour.
    fn seen(
        &self,
        picture: &Picture,
        eye: &Camera,
        shot: &Shot,
    ) -> Vec<(Vector, Vector, [u16; 3])> {
        let [width, height] = shot.size.map(f64::from);
        let unit = shot.scale * shot.to_pixels[0];
        let pixels = (0..shot.size[1]).flat_map(|row| (0..shot.size[0]).map(move |x| [x, row]));
        let pixels = pixels.zip(&picture.pixels).map(|([column, row], colour)| {
            let x = (f64::from(column) + 0.5 - width / 2.0) / unit;
            let y = (height / 2.0 - f64::from(row) - 0.5) / unit;
            let off = plus(plus([0.0; 3], eye.right, x), eye.up, y);
            let (from, along) = if shot.perspective {
                (eye.from, plus(off, eye.forward, 1.0))
            } else {
                (plus(eye.from, off, 1.0), eye.forward)
            };
            let far = dot(&plus(self.at, from, -1.0), &self.faces) / dot(&along, &self.faces);
            assert!(far > 0.0, "the picture has more than the plane in it");
            let toward = sized(along).map(|part| -part);
            (plus(from, along, far), toward, *colour)
        });
        pixels.collect()
    }
}

/// Two pictures of whatever is about a place: in perspective, and without.
fn pictures(from: Vector, to: Vector) -> [(Camera, Shot); 2] {
    let eye = Camera::new(from, to);
    [(true, 20.0), (false, 4.0)].map(|(perspective, scale)| {
        let mut shot = Shot::new([33, 21], eye.viewpoints()[0]);
        shot.perspective = perspective;
        shot.scale = scale;
        shot.background = GROUND;
        (eye, shot)
    })
}

/// A wide sheet on the ground of one shader.
fn floor(paint: &Paint<'_>) -> Vec<Vec<u8>> {
    let mut blocks = vec![model("floor", &[("", HERE)], "floor")];
    blocks.extend(sheet("floor", 400.0, &[&[paint.name]]).blocks());
    blocks.extend(paint.blocks());
    blocks
}

/// What lays the first axis along `x` and the third along `z`, both one long and
/// square to each other, makes everything `size` times as large and moves it.
fn laid(x: Vector, z: Vector, size: f64, at: Vector) -> Matrix {
    let mut matrix = HERE;
    for (column, axis) in [x, cross(&z, &x), z].iter().enumerate() {
        for (row, part) in axis.iter().enumerate() {
            matrix[column * 4 + row] = (part * size) as f32;
        }
    }
    for (row, part) in at.iter().enumerate() {
        matrix[12 + row] = *part as f32;
    }
    matrix
}

#[test]
fn each_scheme_shades_as_its_lights_say() {
    // Sheets that face every way of the axes, each turned and made twice as
    // large by its node, with a light of the artwork's own beside them.
    let ways: [(Vector, Vector); 6] = [
        ([0.6, 0.8, 0.0], [0.0, 0.0, 1.0]),
        ([0.6, 0.8, 0.0], [0.8, -0.6, 0.0]),
        ([0.0, 0.6, 0.8], [1.0, 0.0, 0.0]),
        ([0.0, 0.6, 0.8], [0.0, 0.8, -0.6]),
        ([0.8, 0.0, -0.6], [0.6, 0.0, 0.8]),
        ([0.0, 1.0, 0.0], [0.6, 0.0, -0.8]),
    ];
    let at = [0.5, 0.25, -1.0];
    for (x, faces) in ways {
        let mut blocks = vec![model("sheet", &[("", laid(x, faces, 2.0, at))], "sheet")];
        blocks.extend(sheet("sheet", 200.0, &[&["paint"]]).blocks());
        blocks.extend(STUFF.paint("paint").blocks());
        blocks.extend(Shining::new("own", 1, HERE).blocks());
        let scene = parsed(&blocks);
        // Looked at from before it, and aslant.
        let from = plus(plus(at, faces, 6.0), x, 2.5);
        let from = plus(from, cross(&faces, &x), 1.5);
        for (eye, mut shot) in pictures(from, at) {
            for (scheme, lights, ambient) in TABLE_310 {
                // All of its lights are so far off that each goes one way
                // everywhere. One that goes none is fastened to the camera.
                let lights = lights.lines().map(|line| {
                    let (colour, goes) = line.split_once("> <").unwrap();
                    let way = match three(goes) {
                        [0.0, 0.0, 0.0] => eye.forward,
                        way => sized(way),
                    };
                    (three(colour), way.map(|part| -part), true)
                });
                let lights: Vec<_> = lights.collect();
                // The term is added to the diffuse colour of the material.
                let mut stuff = STUFF;
                let ambient: f64 = ambient.parse().unwrap();
                stuff.diffuse = stuff.diffuse.map(|part| part + ambient);

                shot.lighting = scheme;
                let picture = drawn(&scene, &shot);
                for (_, toward, colour) in (Plane { at, faces }).seen(&picture, &eye, &shot) {
                    let wanted = stuff.seen(faces, toward, [0.0; 3], &lights);
                    near_to(&colour, wanted, CLOSE);
                    if scheme == LightingScheme::Unlit {
                        // Only what it gives off is seen.
                        near_to(&colour, STUFF.emissive, 0.0001);
                    }
                }
            }
        }
    }
}

/// Holds the ground to what the lights of an artwork do there. `lights` tells
/// for a place the colour each has, the way to it and whether it makes
/// highlights.
#[track_caller]
fn holds(
    shining: &[Vec<u8>],
    everywhere: Vector,
    lights: impl Fn(Vector) -> Vec<(Vector, Vector, bool)>,
) {
    let scene = parsed(&[floor(&STUFF.paint("paint")), shining.to_vec()].concat());
    for (eye, shot) in pictures([3.0, -5.0, 6.0], [0.5, 0.0, 0.0]) {
        let picture = drawn(&scene, &shot);
        for (at, toward, colour) in FLOOR.seen(&picture, &eye, &shot) {
            let wanted = STUFF.seen(FLOOR.faces, toward, everywhere, &lights(at));
            near_to(&colour, wanted, CLOSE);
        }
    }
}

#[test]
fn light_from_everywhere_lights_everything_alike() {
    // Two of them, whose colours come together. How strong one is does not
    // count, nor one that is off.
    let mut one = Shining::new("one", 0, moved([1.0, 2.0, 3.0]));
    one.colour = [0.25, 0.5, 0.75];
    one.intensity = 3.0;
    one.weakens = [5.0, 1.0, 1.0];
    let mut other = Shining::new("other", 0, HERE);
    other.colour = [0.5, 0.125, 0.0];
    let mut off = Shining::new("off", 0, HERE);
    off.enabled = false;
    let lights = [one, other, off].map(|light| light.blocks()).concat();
    holds(&lights, [0.75, 0.625, 0.75], |_| Vec::new());
}

#[test]
fn a_light_from_afar_comes_the_way_its_node_looks() {
    // Its node hangs from another that turns it. A node looks along its third
    // axis backwards, which is laid along this way.
    let way = [0.48, 0.64, 0.6];
    let turned = laid([0.8, -0.6, 0.0], way, 3.0, [9.0, 9.0, 9.0]);
    let mut light = Shining::new("sun", 1, HERE);
    light.parents = vec![("holder", moved([5.0, 0.0, -20.0]))];
    light.shines = true;
    light.colour = [0.5, 0.75, 1.0];
    light.intensity = 0.75;
    // Neither of these says anything of what is no place.
    light.weakens = [4.0, 1.0, 0.5];
    light.angle = 10.0;
    let [node, resource] = light.blocks();
    let lights = [group("holder", &[("", turned)]), node, resource];
    holds(&lights, [0.0; 3], |_| {
        vec![([0.375, 0.5625, 0.75], way, true)]
    });
}

#[test]
fn a_lamp_weakens_with_the_distance() {
    let place = [1.0, -1.0, 2.5];
    let mut lamp = Shining::new("lamp", 2, moved(place.map(|part| part as f32)));
    lamp.shines = true;
    lamp.colour = [1.0, 0.875, 0.75];
    lamp.weakens = [0.5, 0.25, 0.125];
    lamp.intensity = 2.0;
    holds(&lamp.blocks(), [0.0; 3], |at| {
        let way = plus(place, at, -1.0);
        let far = dot(&way, &way).sqrt();
        let strength = 2.0 / (0.5 + 0.25 * far + 0.125 * far * far);
        let colour = [1.0, 0.875, 0.75].map(|part| part * strength);
        vec![(colour, sized(way), true)]
    });

    // One that states nothing it weakens by is as strong everywhere, one that
    // makes no highlights makes none, and one below the ground does not light
    // it.
    let mut plain = Shining::new("plain", 2, moved([0.5, 0.5, 3.0]));
    plain.weakens = [0.0; 3];
    plain.colour = [0.75; 3];
    let below = Shining::new("below", 2, moved([0.5, 0.5, -3.0]));
    let lights = [plain, below].map(|light| light.blocks()).concat();
    holds(&lights, [0.0; 3], |at| {
        vec![([0.75; 3], sized(plus([0.5, 0.5, 3.0], at, -1.0)), false)]
    });
}

#[test]
fn a_spot_lights_what_is_in_its_cone() {
    // Sixty degrees wide in all, whose half has this cosine, and pointed down
    // aslant.
    let edge = 0.866_025_403_784_438_6;
    let place = [1.5, -1.0, 4.0];
    let behind = sized([0.25, -0.125, 1.0]);
    let side = sized(cross(&[0.0, 1.0, 0.0], &behind));
    for smooth in [false, true] {
        let mut spot = Shining::new("spot", 3, laid(side, behind, 0.5, place));
        spot.shines = true;
        spot.smooth = smooth;
        spot.angle = 60.0;
        let (lit, dark) = (std::cell::Cell::new(0), std::cell::Cell::new(0));
        holds(&spot.blocks(), [0.0; 3], |at| {
            let way = sized(plus(place, at, -1.0));
            let along = dot(&way, &behind);
            if along < edge {
                dark.set(dark.get() + 1);
                return Vec::new();
            }
            lit.set(lit.get() + 1);
            // A smooth one is whole in its middle and nothing at its edge.
            let strength = if smooth {
                (along - edge) / (1.0 - edge)
            } else {
                1.0
            };
            vec![([strength; 3], way, true)]
        });
        assert!(lit.get() > 100 && dark.get() > 100);
    }
}

/// A sheet of a square eight long.
fn small<'m>(parts: &'m [&'m [&'m str]]) -> Mesh<'m> {
    sheet("small", 8.0, parts)
}

/// Holds what all of a picture shows of a sheet of its own to a normal at each
/// place, in the light of one far-off lamp.
#[track_caller]
fn faces(
    mesh: &Mesh<'_>,
    at: Matrix,
    plane: Plane,
    below: bool,
    mut normal: impl FnMut(Vector) -> Vector,
) {
    // Up one side of the third axis, away from the light and towards it.
    for up in [1.0, -1.0] {
        let way = sized([0.5, 0.25, up]);
        let side = sized(cross(&[0.0, 1.0, 0.0], &way));
        let mut light = Shining::new("sun", 1, laid(side, way, 1.0, [0.0; 3]));
        light.shines = true;
        let mut blocks = vec![model("small", &[("", at)], "small")];
        blocks.extend(mesh.blocks());
        blocks.extend(STUFF.paint("paint").blocks());
        blocks.extend(light.blocks());
        let scene = parsed(&blocks);
        let from = [0.5, -1.0, if below { -3.0 } else { 3.0 }];
        for (eye, mut shot) in pictures(from, [0.0; 3]) {
            // Nothing but the sheet.
            shot.scale *= 2.0;
            let picture = drawn(&scene, &shot);
            for (at, toward, colour) in plane.seen(&picture, &eye, &shot) {
                let lights = [([1.0; 3], way, true)];
                let wanted = STUFF.seen(normal(at), toward, [0.0; 3], &lights);
                near_to(&colour, wanted, CLOSE);
            }
        }
    }
}

#[test]
fn a_face_is_lit_on_the_side_it_is_seen_from() {
    let parts: [&[&str]; 1] = [&["paint"]];
    let lean = [0.6, 0.0, 0.8];
    for (own, sign) in [(lean, 1.0), (lean.map(|part| -part), 1.0)] {
        let mut mesh = small(&parts);
        mesh.normals = vec![own.map(|part| part as f32)];
        for below in [false, true] {
            // Whichever way round it is written, its normal is on the side of
            // whoever looks.
            let sign = if below { -sign } else { sign };
            faces(&mesh, HERE, FLOOR, below, |_| lean.map(|part| part * sign));
        }
    }
    // One that a node stretches along an axis leans the less that way, and one
    // it mirrors leans the other way.
    let mut mesh = small(&parts);
    mesh.normals = vec![lean.map(|part| part as f32)];
    let mut stretched = HERE;
    (stretched[0], stretched[10]) = (2.0, 0.5);
    let wanted = sized([0.6 / 2.0, 0.0, 0.8 / 0.5]);
    faces(&mesh, stretched, FLOOR, false, |_| wanted);
    let mut mirrored = HERE;
    mirrored[0] = -1.0;
    faces(&mesh, mirrored, FLOOR, false, |_| [-0.6, 0.0, 0.8]);

    // One without normals faces the way its plane does.
    mesh.normals.clear();
    faces(&mesh, HERE, FLOOR, false, |_| [0.0, 0.0, 1.0]);
    faces(&mesh, HERE, FLOOR, true, |_| [0.0, 0.0, -1.0]);
}

#[test]
fn a_normal_is_mixed_from_the_corners() {
    // One of the normals leans past where it could be seen from above. What is
    // there is turned away, and nothing turns it back.
    let corners = [[-0.6, -0.64, 0.48], [0.96, 0.0, -0.28], [0.0, 0.6, 0.8]];
    let parts: [&[&str]; 1] = [&["paint"]];
    let mut mesh = sheet("small", 16.0, &parts);
    mesh.smooth = true;
    mesh.normals = corners
        .map(|normal| normal.map(|part| part as f32))
        .to_vec();
    // About its middle, and about where they begin to be turned away.
    for [across, up] in [[0.0, 0.0], [16.0, -5.0]] {
        let mut turned = 0;
        let to = moved([-across as f32, -up as f32, 0.0]);
        for below in [false, true] {
            let sign = if below { -1.0 } else { 1.0 };
            faces(&mesh, to, FLOOR, below, |[x, y, _]| {
                // The first corner is where both are eight less than nought, and
                // each of the others thirty-two along one of them.
                let [x, y] = [x + across, y + up].map(|at| (at + 8.0) / 32.0);
                let ends = corners.iter().zip([1.0 - x - y, x, y]);
                let mixed = ends.fold([0.0; 3], |sum, (own, share)| plus(sum, *own, share));
                turned += usize::from(mixed[2] < 0.0);
                sized(mixed).map(|part| part * sign)
            });
        }
        assert_eq!(turned > 500, across > 0.0, "{turned}");
    }
}

#[test]
fn what_has_no_sides_faces_the_eye() {
    // A line and a point, which have no normals, and the edges of a face that has
    // one.
    let set = |name, positions: &[[f32; 3]], lines: &[[u32; 2]]| Set {
        name,
        positions: positions.to_vec(),
        lines: lines.to_vec(),
        shader: "paint",
    };
    let line = set("line", &[[-2.0, 0.0, 0.0], [2.0, 0.0, 0.0]], &[[0, 1]]);
    let point = set("point", &[[0.0, 2.0, 0.0]], &[]);
    let mut face = small(&[&["paint"]]);
    face.normals = vec![[0.6, 0.0, 0.8]];
    let way = sized([0.5, 0.25, 1.0]);
    let side = sized(cross(&[0.0, 1.0, 0.0], &way));
    let mut light = Shining::new("sun", 1, laid(side, way, 1.0, [0.0; 3]));
    light.shines = true;
    let all = |name: &'static str, own: Vec<Vec<u8>>| {
        let shown = vec![model_from(name, &[("", HERE)], name, 1)];
        let paint = STUFF.paint("paint").blocks().to_vec();
        parsed(&[shown, own, paint, light.blocks().to_vec()].concat())
    };
    let sets = [
        ("line", line.blocks(), [0.0; 3]),
        ("point", point.blocks(), [0.0, 2.0, 0.0]),
    ];
    for (name, blocks, middle) in sets {
        let scene = all(name, blocks);
        for from in [[0.5, -1.0, 6.0], [1.0, -4.0, -3.0]] {
            for (eye, mut shot) in pictures(from, middle) {
                // Eight pixels to a unit of the plane, so that it is wide enough
                // to have all of a pixel.
                shot.to_pixels = [8.0, 0.0, 0.0, -8.0, 16.5, 10.5];
                shot.scale /= 8.0;
                let picture = drawn(&scene, &shot);
                // The eye looks at its middle.
                let toward = eye.forward.map(|part| -part);
                let lights = [([1.0; 3], way, true)];
                let wanted = STUFF.seen(toward, toward, [0.0; 3], &lights);
                near_to(&picture.pixels[10 * 33 + 16], wanted, CLOSE);
            }
        }
    }

    // An edge is lit as its face is, and a face is the first that has the edge.
    let scene = all("small", face.blocks());
    let mut shot = above(
        [0.0, -4.0],
        [33, 21],
        RenderMode::new(RenderStyle::ShadedWireframe),
    );
    shot.lighting = LightingScheme::Artwork;
    let toward = [0.0, 0.0, 1.0];
    let lights = [([1.0; 3], way, true)];
    let wanted = STUFF.seen([0.6, 0.0, 0.8], toward, [0.0; 3], &lights);
    let picture = drawn(&scene, &shot);
    near_to(&picture.pixels[10 * 33 + 16], wanted, CLOSE);
    near_to(&picture.pixels[2 * 33 + 16], GROUND, CLOSE);
}

#[test]
fn an_illustration_leaves_nothing_in_the_dark() {
    // Half of its diffuse colour besides, of what lights light, and nothing more
    // of what none does.
    let mut plain = STUFF.paint("paint");
    plain.lit = false;
    for (paint, more) in [(STUFF.paint("paint"), 0.5), (plain, 0.0)] {
        let scene = parsed(&floor(&paint));
        for lighting in [LightingScheme::Unlit, LightingScheme::Night] {
            for (_, mut shot) in pictures([3.0, -5.0, 6.0], [0.5, 0.0, 0.0]) {
                shot.lighting = lighting;
                let solid = drawn(&scene, &shot);
                shot.mode = RenderMode::new(RenderStyle::ShadedIllustration);
                let picture = drawn(&scene, &shot);
                for (one, other) in picture.pixels.iter().zip(&solid.pixels) {
                    let other = other.map(|part| f64::from(part) / 65535.0);
                    let wanted = plus(other, STUFF.diffuse, more);
                    near_to(one, wanted.map(|part| part.min(1.0)), 0.0001);
                }
            }
        }
    }
}

#[test]
fn fog_thickens_with_the_distance() {
    let colour = [0.75, 0.5, 0.25];
    type Left = fn(f64) -> f64;
    let curves: [(FogCurve, Left); 3] = [
        // From one at the near distance to nothing at the far one.
        (FogCurve::Linear, |far| (12.0 - far) / (12.0 - 6.0)),
        // A hundredth to the power of the share of the way there, and of the
        // square of that.
        (FogCurve::Exponential, |far| 0.01f64.powf(far / 12.0)),
        (FogCurve::Square, |far| 0.01f64.powf(far * far / 144.0)),
    ];
    let mut paint = Paint::new("paint", [0.0, 0.5, 1.0]);
    paint.lit = false;
    let opaque = parsed(&floor(&paint));
    paint.opacity = 0.5;
    let thin = parsed(&floor(&paint));
    for (curve, clear) in curves {
        for alpha in [1.0, 0.25] {
            let fog = Fog {
                curve,
                colour: [0.75, 0.5, 0.25, alpha],
                near: 6.0,
                far: 12.0,
            };
            let [mut clearest, mut thickest] = [0.0f64, 1.0f64];
            for (eye, mut shot) in pictures([3.0, -5.0, 6.0], [0.5, 0.0, 0.0]) {
                shot.view = Some(View {
                    passes: vec![Name::default()],
                    fog: Some(fog),
                });
                let [solid, through] = [&opaque, &thin].map(|scene| drawn(scene, &shot));
                let seen = FLOOR.seen(&solid, &eye, &shot);
                for ((at, _, solid), through) in seen.into_iter().zip(through.pixels) {
                    // The distance is told along the way one looks.
                    let far = dot(&plus(at, eye.from, -1.0), &eye.forward);
                    let clear = clear(far).clamp(0.0, 1.0);
                    clearest = clearest.max(clear);
                    thickest = thickest.min(clear);
                    // As much of the fog as its alpha says.
                    let left = 1.0 - (1.0 - clear) * f64::from(alpha);
                    let wanted = under(colour, [0.0, 0.5, 1.0], left);
                    near_to(&solid, wanted, CLOSE);
                    // What is behind everything has no distance, and is seen
                    // through the surface as it is without fog.
                    near_to(&through, under(GROUND, wanted, 0.5), CLOSE);
                }
            }
            assert!(clearest > thickest * 3.0, "{clearest}, {thickest}");
        }
    }
    // At the far distance a hundredth is left, by either of the curves.
    for curve in [FogCurve::Exponential, FogCurve::Square] {
        let fog = Fog {
            curve,
            colour: [0.0, 0.0, 0.0, 1.0],
            near: 0.0,
            far: 7.0,
        };
        assert!((fog.left(7.0) - 0.01).abs() < 1e-12);
        assert_eq!(fog.left(0.0), 1.0);
    }
}
