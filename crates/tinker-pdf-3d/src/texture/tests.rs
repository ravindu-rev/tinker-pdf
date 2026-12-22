//! Textures on surfaces, held to where ECMA-363 9.8.3.10 has them and to what
//! 9.8.5 puts them together from.

use std::f64::consts::PI;

use super::*;
use crate::mode::{RenderMode, RenderStyle};
use crate::raster::tests::support::{
    file, model, plain, sheet, texture, Layer as Laid, Matrix, Paint, HERE,
};
use crate::raster::tests::{above, drawn, near_to, parsed, plainly, plus, sized, under};
use crate::raster::tests::{Eye as Camera, Vector, GROUND};
use crate::raster::{cross, Shot};
use crate::scene::{Kind, Name, Warning};

/// Red, green and blue of the texture's file.
const RGB: u8 = 0x0E;
const PNG: u8 = 2;

/// A picture that says of each place how far across it is, in red, and how far
/// down, in green.
fn ramp(side: u8) -> Vec<u8> {
    let part = |at: u8| (255.0 * (f64::from(at) + 0.5) / f64::from(side)).round() as u8;
    let pixels = (0..side).flat_map(|row| (0..side).map(move |column| [column, row]));
    let samples: Vec<u8> = pixels
        .flat_map(|[column, row]| [part(column), part(row), 51])
        .collect();
    plain([side, side], 3, &samples)
}

/// A shader with textures and no light, which is white where it has none.
fn paint<'p>(layers: Vec<Laid<'p>>) -> Paint<'p> {
    let mut paint = Paint::new("paint", [1.0; 3]);
    paint.lit = false;
    paint.layers = layers;
    paint
}

/// What the corners of a face of [`sheet`] have where the square it has all of
/// goes from nought to one across, from its left, and down, from its top.
const SQUARE: [[f32; 4]; 3] = [
    [0.0, 1.0, 9.0, 9.0],
    [2.0, 1.0, 9.0, 9.0],
    [0.0, -1.0, 9.0, 9.0],
];

/// A sheet of a square eight long with these layers of coordinates, a shader and
/// textures.
fn sheeted(
    layers: &[(u32, [[f32; 4]; 3])],
    paint: &Paint<'_>,
    textures: &[Vec<Vec<u8>>],
) -> Vec<Vec<u8>> {
    let mut mesh = sheet("sheet", 8.0, &[&["paint"]]);
    mesh.layers = layers
        .iter()
        .map(|(numbers, own)| (*numbers, own.to_vec()))
        .collect();
    let mut blocks = vec![model("sheet", &[("", HERE)], "sheet")];
    blocks.extend(mesh.blocks());
    blocks.extend(paint.blocks());
    blocks.extend(textures.iter().flatten().cloned());
    blocks
}

fn solid(at: [f64; 2], size: [u32; 2]) -> Shot {
    above(at, size, RenderMode::new(RenderStyle::Solid))
}

/// The places in the world that the pixels of a picture from [`above`] have in
/// their middles.
fn places(shot: &Shot, [x, y]: [f64; 2]) -> impl Iterator<Item = [f64; 2]> {
    let [width, height] = shot.size;
    let middle = [width, height].map(|size| f64::from(size) / 2.0);
    let pixels = (0..height).flat_map(move |row| (0..width).map(move |column| [column, row]));
    pixels.map(move |[column, row]| {
        let across = f64::from(column) + 0.5 - middle[0];
        let up = middle[1] - f64::from(row) - 0.5;
        [x + across / 10.0, y + up / 10.0]
    })
}

/// A matrix whose columns are these.
fn matrix(columns: [[f64; 4]; 4]) -> Matrix {
    let mut parts = columns.iter().flatten();
    std::array::from_fn(|_| *parts.next().expect("sixteen") as f32)
}

/// Holds a picture of a ramp to where each of its pixels falls on that, or
/// nothing where a pixel of the picture has more of it than one place. Within a
/// pixel and a half of a side it is not a straight line any longer, so those are
/// left out.
#[track_caller]
fn falls(
    scene: &Scene<'_>,
    shot: &Shot,
    places: impl Iterator<Item = [f64; 2]>,
    on: impl Fn([f64; 2]) -> Option<[f64; 2]>,
) {
    let picture = drawn(scene, shot);
    let mut held = 0;
    let (mut least, mut most) = ([1.0f64; 2], [0.0f64; 2]);
    for (place, colour) in places.zip(&picture.pixels) {
        let Some([across, down]) = on(place) else {
            continue;
        };
        let inside = |at: f64| at > 0.04 && at < 0.96;
        if inside(across) && inside(down) {
            near_to(colour, [across, down, 0.2], 0.005);
            held += 1;
            for (axis, at) in [across, down].into_iter().enumerate() {
                least[axis] = least[axis].min(at);
                most[axis] = most[axis].max(at);
            }
        }
    }
    // Enough of it, and not all of one place.
    assert!(held > picture.pixels.len() / 3, "{held}");
    assert!(most[0] - least[0] > 0.2 || most[1] - least[1] > 0.2);
}

#[test]
fn a_surface_has_its_textures_where_its_coordinates_put_them() {
    let textures = [texture("ramp", [64, 64], RGB, &[(PNG, RGB, &ramp(64))])];
    let shot = solid([0.0, 0.0], [79, 79]);
    // The upper left corner of the square is the upper left of the texture. Of
    // more numbers than its layer has nothing counts.
    let square = |[x, y]: [f64; 2]| Some([(x + 4.0) / 8.0, (4.0 - y) / 8.0]);
    let scene = parsed(&sheeted(
        &[(2, SQUARE)],
        &paint(vec![Laid::new("ramp")]),
        &textures,
    ));
    falls(&scene, &shot, places(&shot, [0.0; 2]), square);

    // By the second layer and not by the first; and by the numbers of a first
    // that has all four, of which the last is what the others are parts of.
    let mut second = Laid::new("ramp");
    second.channel = 1;
    let wrong = [[0.5, 0.5, 0.0, 1.0]; 3];
    let scene = parsed(&sheeted(
        &[(4, wrong), (3, SQUARE)],
        &paint(vec![second]),
        &textures,
    ));
    falls(&scene, &shot, places(&shot, [0.0; 2]), square);
    let four = [
        [0.0, 1.0, 0.0, 1.0],
        [2.0, 1.0, 0.0, 3.0],
        [0.0, -1.0, 0.0, 1.0],
    ];
    let scene = parsed(&sheeted(
        &[(4, four)],
        &paint(vec![Laid::new("ramp")]),
        &textures,
    ));
    falls(&scene, &shot, places(&shot, [0.0; 2]), |[x, y]| {
        // The last grows by two over two squares.
        let [u, v] = square([x, y])?;
        Some([u / (1.0 + u), v / (1.0 + u)])
    });

    // Through a matrix, which takes the first number down and the second across,
    // each half as far, and starts elsewhere; then the third, which is nought,
    // and the last, one, count twice.
    let mut turned = Laid::new("ramp");
    turned.matrix = matrix([
        [0.0, 1.0, 0.0, 0.0],
        [1.0, 0.0, 0.0, 0.0],
        [7.0, 7.0, 7.0, 7.0],
        [0.5, 0.25, 0.0, 2.0],
    ]);
    let scene = parsed(&sheeted(&[(2, SQUARE)], &paint(vec![turned]), &textures));
    falls(&scene, &shot, places(&shot, [0.0; 2]), |place| {
        let [u, v] = square(place)?;
        Some([(v + 0.5) / 2.0, (u + 0.25) / 2.0])
    });

    // A layer it has not leaves the surface as it is without.
    let mut missing = Laid::new("ramp");
    missing.channel = 2;
    let scene = parsed(&sheeted(&[(2, SQUARE)], &paint(vec![missing]), &textures));
    let picture = drawn(&scene, &shot);
    assert!(picture.pixels.iter().all(|pixel| *pixel == [65535; 3]));
}

#[test]
fn a_texture_is_wrapped_round_a_plane_a_cylinder_and_a_ball() {
    // Where the thing it is wrapped round lies in the model, three times as large
    // as without.
    let z = sized([0.6, 0.3, 1.0]);
    let x = sized(cross(&[0.0, 1.0, 0.0], &z));
    let y = cross(&z, &x);
    let middle = [0.5, -1.0, -0.75];
    let size = 3.0;
    let column = |axis: Vector| [axis[0] * size, axis[1] * size, axis[2] * size, 0.0];
    let last = [middle[0], middle[1], middle[2], 1.0];
    let wrap = matrix([column(x), column(y), column(z), last]);
    // And where a place of the model is by that.
    let beside = |[across, up]: [f64; 2]| {
        let off = plus([across, up, 0.0], middle, -1.0);
        [x, y, z].map(|axis| dot(&off, &axis) / size)
    };
    // What brings the numbers it makes of the sheet within the picture.
    let halved = matrix([
        [0.5, 0.0, 0.0, 0.0],
        [0.0, 0.5, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.5, 0.5, 0.0, 1.0],
    ]);
    let textures = [texture("ramp", [128, 128], RGB, &[(PNG, RGB, &ramp(128))])];
    let turn = |x: f64, y: f64| {
        let angle = y.atan2(x) / (2.0 * PI);
        angle - angle.floor()
    };
    let shot = solid([0.0, 0.0], [79, 79]);
    for mode in 1..=3 {
        let mut layer = Laid::new("ramp");
        layer.mode = mode;
        layer.wrap = wrap;
        if mode < 3 {
            layer.matrix = halved;
        }
        // The mesh's own coordinates say nothing of it.
        let scene = parsed(&sheeted(&[(2, SQUARE)], &paint(vec![layer]), &textures));
        falls(&scene, &shot, places(&shot, [0.0; 2]), |place| {
            let [x, y, z] = beside(place);
            let half = |at: f64| 0.5 + at / 2.0;
            // Near the axis there is all of a turn in one pixel.
            let near = x.hypot(y) < 0.15;
            match mode {
                1 => Some([half(x), half(y)]),
                2 => (!near).then(|| [half(turn(x, y)), half(z)]),
                _ => (!near).then(|| {
                    let down = (z / (x * x + y * y + z * z).sqrt()).acos() / PI;
                    [turn(x, y), down]
                }),
            }
        });
    }

    // One round a thing without depth is nowhere, and is not on the surface.
    let mut layer = Laid::new("ramp");
    layer.mode = 1;
    layer.wrap[8..11].fill(0.0);
    let scene = parsed(&sheeted(&[(2, SQUARE)], &paint(vec![layer]), &textures));
    let picture = drawn(&scene, &shot);
    assert!(picture.pixels.iter().all(|pixel| *pixel == [65535; 3]));
}

#[test]
fn a_seam_is_no_wider_than_a_pixel() {
    // Straight above the axis of a cylinder all of the way round is in the
    // picture, and where a turn ends it begins: there is the end of the texture,
    // and its beginning beside it, and nothing of its middle.
    let sides = [0, 255].map(|end| [end, end, end]);
    let samples: Vec<u8> = (0..64)
        .flat_map(|at| sides[usize::from(at / 32 % 2 == 1)])
        .collect();
    let textures = [texture(
        "half",
        [64, 1],
        RGB,
        &[(PNG, RGB, &plain([64, 1], 3, &samples))],
    )];
    for mode in [2, 3] {
        for repeated in [[true; 2], [false; 2]] {
            let mut layer = Laid::new("half");
            layer.mode = mode;
            layer.repeated = repeated;
            let scene = parsed(&sheeted(&[], &paint(vec![layer]), &textures));
            let shot = solid([0.0, 0.0], [77, 77]);
            let picture = drawn(&scene, &shot);
            for ([x, y], colour) in places(&shot, [0.0; 2]).zip(&picture.pixels) {
                // Black for the first half of a turn and white for the second,
                // but within a pixel or so of where it goes over.
                if x.hypot(y) > 0.8 && y.abs() > 0.25 {
                    let wanted = if y > 0.0 { 0 } else { 65535 };
                    assert_eq!(*colour, [wanted; 3], "{mode}, at {x} and {y}");
                }
            }
        }
    }
}

#[test]
fn a_mirroring_surface_has_what_a_ball_would_mirror() {
    // Five sheets that lean one way each, in perspective and without. At each
    // place the texture is a picture of a ball that mirrors what is round it, at
    // the place on the ball that mirrors what the surface does there.
    let textures = [texture("ramp", [128, 128], RGB, &[(PNG, RGB, &ramp(128))])];
    let eye = Camera::new([1.0, -7.0, 2.0], [0.0, 0.0, 0.5]);
    let ways = [
        [0.0, 0.0, 0.0],
        [0.5, 0.0, 0.0],
        [-0.5, 0.0, 0.0],
        [0.0, 0.0, 0.6],
        [0.2, 0.0, -0.4],
    ];
    for off in ways {
        let faces = sized(plus(off, eye.forward, -1.0));
        let x = sized(cross(&[0.0, 1.0, 0.25], &faces));
        let y = cross(&faces, &x);
        let column = |axis: Vector| [axis[0], axis[1], axis[2], 0.0];
        let at = matrix([column(x), column(y), column(faces), [0.0, 0.0, 0.5, 1.0]]);
        let mut layer = Laid::new("ramp");
        layer.mode = 4;
        // It is nothing to a mirror where a texture would be wrapped round.
        layer.wrap = [0.0; 16];
        let paint = paint(vec![layer]);
        let mut blocks = sheeted(&[], &paint, &textures);
        blocks[0] = model("sheet", &[("", at)], "sheet");
        let scene = parsed(&blocks);
        for (perspective, scale) in [(true, 60.0), (false, 9.0)] {
            let mut shot = Shot::new([33, 21], eye.viewpoints()[0]);
            shot.perspective = perspective;
            shot.scale = scale;
            shot.background = GROUND;
            let picture = drawn(&scene, &shot);
            for (at, colour) in picture.pixels.iter().enumerate() {
                let right = ((at % 33) as f64 + 0.5 - 16.5) / scale;
                let up = (10.5 - (at / 33) as f64 - 0.5) / scale;
                let off = plus(plus([0.0; 3], eye.right, right), eye.up, up);
                let toward = if perspective {
                    sized(plus(off, eye.forward, 1.0)).map(|part| -part)
                } else {
                    eye.forward.map(|part| -part)
                };
                // What is mirrored there comes from this way.
                let turned = plus(
                    faces.map(|part| 2.0 * dot(&faces, &toward) * part),
                    toward,
                    -1.0,
                );
                // A ball seen from far off mirrors that where it faces halfway
                // between that way and the one it is seen from.
                let out = eye.forward.map(|part| -part);
                let ball = sized(plus(turned, out, 1.0));
                let [right, up] = [eye.right, eye.up].map(|axis| dot(&ball, &axis));
                let wanted = [(1.0 + right) / 2.0, (1.0 - up) / 2.0, 0.2];
                near_to(colour, wanted, 0.005);
            }
        }
    }
}

#[test]
fn a_texture_ends_or_goes_on_past_its_edges() {
    let side = 16;
    let textures = [texture("ramp", [16, 16], RGB, &[(PNG, RGB, &ramp(side))])];
    // From one before the texture to two after it, both ways.
    let wide = SQUARE.map(|[u, v, s, t]| [u * 4.0 - 1.5, v * 4.0 - 1.5, s, t]);
    let shot = solid([0.0, 0.0], [79, 79]);
    for repeated in [[false, false], [true, false], [false, true], [true, true]] {
        let mut layer = Laid::new("ramp");
        layer.repeated = repeated;
        let scene = parsed(&sheeted(&[(2, wide)], &paint(vec![layer]), &textures));
        let picture = drawn(&scene, &shot);
        for ([x, y], colour) in places(&shot, [0.0; 2]).zip(&picture.pixels) {
            let on = [(x + 4.0) / 2.0 - 1.5, (4.0 - y) / 2.0 - 1.5];
            let mut wanted = [0.0, 0.0, 0.2];
            for axis in 0..2 {
                // Between the middles of its first and its last pixel it is a
                // straight line. Past those it stays, or goes over to the other.
                let half = 0.5 / f64::from(side);
                wanted[axis] = if repeated[axis] {
                    let on = on[axis] - on[axis].floor();
                    let from_end = (on + half).fract();
                    if from_end < 2.0 * half {
                        let share = from_end / (2.0 * half);
                        (1.0 - half) * (1.0 - share) + half * share
                    } else {
                        on
                    }
                } else {
                    on[axis].clamp(half, 1.0 - half)
                };
            }
            near_to(colour, wanted, 0.004);
        }
    }
}

#[test]
fn a_texture_seen_small_is_what_it_is_on_average() {
    // Fifty times as many pixels across as the picture has, one black and the
    // next white, over and over; and a column of each beside the other, which is
    // only small one way.
    let checks = |[wide, high]: [u8; 2]| {
        let pixels = (0..high).flat_map(|row| (0..wide).map(move |column| (row + column) % 2));
        let samples: Vec<u8> = pixels.map(|odd| odd * 255).collect();
        plain([wide, high], 1, &samples)
    };
    let shot = solid([0.0, 0.0], [79, 79]);
    let of = |size: [u8; 2], times: [f32; 2]| {
        let textures = [texture(
            "checks",
            size.map(u32::from),
            0x10,
            &[(PNG, 0x10, &checks(size))],
        )];
        let mut layer = Laid::new("checks");
        layer.repeated = [true; 2];
        let wide = SQUARE.map(|[u, v, s, t]| [u * times[0], v * times[1], s, t]);
        parsed(&sheeted(&[(2, wide)], &paint(vec![layer]), &textures))
    };
    for (size, times) in [
        ([64, 64], [60.0, 60.0]),
        ([64, 1], [60.0, 1.0]),
        ([1, 64], [0.01, 60.0]),
    ] {
        for pixel in drawn(&of(size, times), &shot).pixels {
            near_to(&pixel, [0.5; 3], 0.003);
        }
    }
    // Looked at along the ground, where it is smaller and smaller as far as one
    // can see, it goes over from what it is to that.
    let mut floor = sheet("sheet", 8000.0, &[&["paint"]]);
    floor.layers = vec![(
        2,
        SQUARE
            .map(|[u, v, s, t]| [u * 2000.0, v * 2000.0, s, t])
            .to_vec(),
    )];
    let mut layer = Laid::new("checks");
    layer.repeated = [true; 2];
    let mut blocks = vec![model("sheet", &[("", HERE)], "sheet")];
    blocks.extend(floor.blocks());
    blocks.extend(paint(vec![layer]).blocks());
    blocks.extend(texture(
        "checks",
        [2, 2],
        0x10,
        &[(PNG, 0x10, &checks([2, 2]))],
    ));
    let scene = parsed(&blocks);
    let eye = Camera::new([0.3, 0.7, 2.0], [0.6, 20.0, 0.0]);
    let mut shot = Shot::new([64, 48], eye.viewpoints()[0]);
    shot.scale = 48.0;
    shot.background = GROUND;
    let picture = drawn(&scene, &shot);
    let row = |row: usize| &picture.pixels[row * 64..(row + 1) * 64];
    // The horizon is a little above the middle, and close below it all is grey.
    let sky = (0..48).take_while(|at| row(*at)[0] == GROUND.map(|c| (c * 65535.0).round() as u16));
    let sky = sky.count();
    assert!(sky > 10 && sky < 24, "{sky}");
    for at in sky + 1..sky + 4 {
        for pixel in row(at) {
            near_to(pixel, [0.5; 3], 0.01);
        }
    }
    // The nearest of it has both of its colours, or nearly.
    let near = (36..48).flat_map(row).map(|pixel| pixel[0]);
    let (least, most) = (near.clone().min(), near.max());
    assert!(
        least < Some(3000) && most > Some(62000),
        "{least:?}, {most:?}"
    );
}

#[test]
fn an_average_goes_by_what_can_be_seen() {
    // Opaque blue beside red that cannot be seen at all, and both seen as one:
    // half as opaque, and blue.
    let samples: Vec<u8> = (0..64)
        .flat_map(|at| {
            if at % 2 == 0 {
                [0, 0, 255, 255]
            } else {
                [255, 0, 0, 0]
            }
        })
        .collect();
    let image = plain([64, 1], 4, &samples);
    let textures = [texture("two", [64, 1], 0x0F, &[(PNG, 0x0F, &image)])];
    let wide = SQUARE.map(|[u, v, s, t]| [u * 60.0, v, s, t]);
    let shot = solid([0.0, 0.0], [21, 21]);
    for (alpha, wanted) in [
        (true, under(GROUND, [0.0, 0.0, 1.0], 0.5)),
        // Where its alpha does not count all of it is seen.
        (false, [0.5, 0.0, 0.5]),
    ] {
        let mut layer = Laid::new("two");
        (layer.alpha, layer.repeated) = (alpha, [true; 2]);
        let scene = parsed(&sheeted(&[(2, wide)], &paint(vec![layer]), &textures));
        for pixel in drawn(&scene, &shot).pixels {
            near_to(&pixel, wanted, 0.003);
        }
    }

    // Seen large, what is between the two is blue all the way, and less of it.
    let image = plain([2, 1], 4, &samples[..8]);
    let textures = [texture("two", [2, 1], 0x0F, &[(PNG, 0x0F, &image)])];
    let mut layer = Laid::new("two");
    layer.alpha = true;
    let mut plain = Paint::new("low", [0.5, 0.25, 0.75]);
    plain.lit = false;
    let blocks = sheeted(&[(2, SQUARE)], &paint(vec![layer]), &textures);
    let mut both = sheet("sheet", 8.0, &[&["low", "paint"]]);
    both.layers = vec![(2, SQUARE.to_vec())];
    // And over whatever the shader before it has drawn.
    let behind = [blocks.clone(), both.blocks(), plain.blocks().to_vec()].concat();
    for (blocks, behind) in [(blocks, GROUND), (behind, [0.5, 0.25, 0.75])] {
        let pixels = drawn(&parsed(&blocks), &shot).pixels;
        for ([x, _], pixel) in places(&shot, [0.0, 0.0]).zip(&pixels) {
            // The middles of the two are four of the sheet's units apart.
            let share = 0.5 - x / 4.0;
            near_to(pixel, under(behind, [0.0, 0.0, 1.0], share), 0.001);
        }
    }
}

/// The colour of a sheet with one texture all over it, whose images are these,
/// of a texture of a kind.
fn colour(kind: u8, size: [u32; 2], images: &[(u8, u8, &[u8])], at: [f64; 2]) -> [u16; 3] {
    let textures = [texture("own", size, kind, images)];
    let mut layer = Laid::new("own");
    layer.alpha = true;
    let scene = parsed(&sheeted(&[(2, SQUARE)], &paint(vec![layer]), &textures));
    drawn(&scene, &solid(at, [1, 1])).pixels[0]
}

#[test]
fn a_texture_is_put_together_from_its_images() {
    let one = |samples: &[u8]| plain([1, 1], samples.len() as u8, samples);
    let share = |part: u8| f64::from(part) / 255.0;
    let seen = |colour: [u8; 3], alpha: u8| under(GROUND, colour.map(share), share(alpha));
    let grey = one(&[51]);
    let both = one(&[102, 153]);
    let three = one(&[51, 102, 153]);
    let four = one(&[51, 102, 153, 204]);
    let [red, green, blue, alpha] = [10, 20, 30, 40].map(|part| one(&[part]));
    // What each kind of texture is made of (9.8.5.1.4.2), and what that is.
    type Images<'i> = Vec<(u8, u8, &'i [u8])>;
    let rows: [(u8, Images<'_>, Vector); 11] = [
        (0x0E, vec![(2, 0x0E, &three)], seen([51, 102, 153], 255)),
        (0x0F, vec![(2, 0x0F, &four)], seen([51, 102, 153], 204)),
        (0x10, vec![(3, 0x10, &grey)], seen([51; 3], 255)),
        (0x11, vec![(4, 0x11, &both)], seen([102; 3], 153)),
        // Colours from one and the alpha from another, which may have it as its
        // grey or beside that.
        (
            0x0F,
            vec![(1, 0x0E, &three), (2, 0x01, &alpha)],
            seen([51, 102, 153], 40),
        ),
        (
            0x0F,
            vec![(1, 0x0E, &three), (2, 0x01, &both)],
            seen([51, 102, 153], 153),
        ),
        (
            0x0F,
            vec![(2, 0x0E, &four), (2, 0x01, &alpha)],
            seen([51, 102, 153], 40),
        ),
        // One for each channel.
        (
            0x0F,
            vec![
                (2, 0x08, &red),
                (2, 0x04, &green),
                (2, 0x02, &blue),
                (2, 0x01, &alpha),
            ],
            seen([10, 20, 30], 40),
        ),
        // Of a picture of colours only what is asked of it.
        (
            0x0E,
            vec![(2, 0x0A, &three), (2, 0x04, &green)],
            seen([51, 20, 153], 255),
        ),
        // What none of them gives takes nothing away.
        (0x0E, vec![(2, 0x08, &red)], seen([10, 255, 255], 255)),
        (0x01, vec![(2, 0x01, &alpha)], seen([255; 3], 40)),
    ];
    for (kind, images, wanted) in rows {
        near_to(&colour(kind, [1, 1], &images, [0.0; 2]), wanted, 0.00002);
    }

    // The first says how large the texture is, whatever the file does, and each
    // of its pixels has the nearest of the others.
    let two = plain([2, 1], 1, &[0, 255]);
    let four = plain([4, 4], 1, &[&[0; 8][..], &[255; 8]].concat());
    let images: [(u8, u8, &[u8]); 2] = [(2, 0x0C, &two), (2, 0x02, &four)];
    for (at, wanted) in [(-3.0, [0.0, 0.0, 0.0]), (3.0, [1.0, 1.0, 0.0])] {
        near_to(&colour(0x0E, [9, 9], &images, [at, 0.0]), wanted, 0.00002);
    }
}

#[test]
fn each_texture_goes_over_what_is_under_it() {
    // 9.8.3.10.3, over a colour and over another texture.
    let one = |samples: &[u8]| plain([1, 1], samples.len() as u8, samples);
    let low = [0.4, 0.8, 0.2];
    let high = [0.6, 0.2, 1.0];
    let textures = [
        texture("low", [1, 1], 0x0E, &[(PNG, 0x0E, &one(&[102, 204, 51]))]),
        texture(
            "high",
            [1, 1],
            0x0F,
            &[(PNG, 0x0F, &one(&[153, 51, 255, 51]))],
        ),
    ];
    let own: Vector = [0.75, 0.5, 0.25];
    let shot = solid([0.0, 0.0], [1, 1]);
    let times = |one: Vector, other: Vector| std::array::from_fn(|c| one[c] * other[c]);
    let half = high.map(|part| part / 2.0);
    // The blend, what it goes by where that is not the alpha, and what comes of
    // what is under it.
    type Row = (u8, Option<f32>, Box<dyn Fn(Vector) -> Vector>);
    let rows: [Row; 6] = [
        (0, None, Box::new(move |under| times(half, under))),
        (1, None, Box::new(move |under| plus(half, under, 1.0))),
        (2, None, Box::new(move |_| half)),
        (3, None, Box::new(move |behind| under(behind, half, 0.2))),
        (
            3,
            Some(0.75),
            Box::new(move |behind| under(behind, half, 0.75)),
        ),
        // A constant is nothing to a blend that goes by none.
        (0, Some(0.75), Box::new(move |under| times(half, under))),
    ];
    for (blend, constant, wanted) in rows {
        for alpha in [true, false] {
            for (layers, behind) in [(1, own), (2, low)] {
                let mut top = Laid::new("high");
                (top.blend, top.constant) = (blend, constant);
                (top.alpha, top.intensity) = (alpha, 0.5);
                top.channel = 1;
                let mut all = vec![Laid::new("low"), top];
                all.drain(..2 - layers);
                let mut paint = paint(all);
                paint.diffuse = own.map(|part| part as f32);
                let scene = parsed(&sheeted(&[(2, SQUARE), (2, SQUARE)], &paint, &textures));
                // Where its alpha does not count it is one.
                let by_alpha = blend == 3 && constant.is_none();
                let colour = if by_alpha && !alpha {
                    half
                } else {
                    wanted(behind).map(|part| part.min(1.0))
                };
                // What is blended by its alpha has spent it.
                let opacity = if alpha && !by_alpha { 0.2 } else { 1.0 };
                let wanted = under(GROUND, colour, opacity);
                near_to(&drawn(&scene, &shot).pixels[0], wanted, 0.00002);
            }
        }
    }

    // Edges and vertices are lit and nothing more, and one colour is one.
    let mut paint = paint(vec![Laid::new("low")]);
    paint.diffuse = own.map(|part| part as f32);
    let scene = parsed(&sheeted(&[(2, SQUARE)], &paint, &textures));
    let mut shot = solid([0.0, -4.0], [1, 1]);
    for (style, wanted) in [
        (RenderStyle::Solid, under(GROUND, low, 0.5)),
        (RenderStyle::ShadedWireframe, own),
        (RenderStyle::ShadedIllustration, crate::raster::tests::EDGE),
    ] {
        shot.mode.style = style;
        near_to(&drawn(&scene, &shot).pixels[0], wanted, 0.00002);
    }
}

#[test]
fn a_texture_that_is_not_there_is_left_out_and_named() {
    // The images are no such thing, or have less in them than they say, or are
    // none at all; and one is in another file.
    let good = plain([1, 1], 3, &[51, 102, 153]);
    let short = plain([2, 2], 3, &[51, 102, 153]);
    let empty = plain([0, 7], 3, &[]);
    let unknown = plain([1, 1], 9, &[1, 2, 3]);
    let image = |bytes: &[u8]| texture("own", [1, 1], 0x0E, &[(PNG, 0x0E, bytes)]);
    let shot = solid([0.0, 0.0], [3, 3]);
    let mut second = Laid::new("own");
    // The same texture twice, once with an alpha that counts.
    (second.channel, second.alpha, second.blend) = (1, true, 0);
    let mut paint = paint(vec![Laid::new("own"), second]);
    paint.diffuse = [0.5, 0.25, 0.75];
    let of = |own: Vec<Vec<u8>>| {
        let blocks = sheeted(&[(2, SQUARE), (2, SQUARE)], &paint, &[own]);
        Scene::parse(file(&blocks)).expect("a file").into_owned()
    };
    let rows = [
        (of(image(&short)), true, Refused::Broken),
        (of(image(&empty)), true, Refused::Broken),
        (of(image(&unknown)), true, Refused::Broken),
        (of(image(&[1])), true, Refused::CutOff),
        (of(texture("own", [1, 1], 0x0E, &[])), true, Refused::CutOff),
        (of(image(&good)), false, Refused::Undecoded),
        (of(elsewhere("own")), true, Refused::Elsewhere),
    ];
    for (scene, decoded, why) in rows {
        let scene = if decoded {
            scene.with_decoder(plainly)
        } else {
            scene
        };
        let picture = scene.draw(&shot, &mut Budget::new()).expect("draws");
        assert_eq!(picture.bare, [(Name::from("own"), why)]);
        assert_eq!(picture.lost, []);
        // It is what it is without, and seen through no more than that.
        for pixel in &picture.pixels {
            near_to(pixel, [0.5, 0.25, 0.75], 0.00002);
        }
        // One that no shader on the picture has is not missed.
        let mut away = shot.clone();
        away.mode = RenderMode::new(RenderStyle::Wireframe);
        let picture = scene.draw(&away, &mut Budget::new()).expect("draws");
        assert_eq!(picture.bare, []);
    }

    // A file with none of the name has the default one, which nothing has to
    // decode: white in its upper left and its lower right (8.4.1).
    let scene = of(Vec::new());
    let missing = Warning::Missing {
        kind: Kind::Texture,
        name: Name::from("own"),
    };
    assert_eq!(scene.warnings, [missing]);
    let orange = [1.0, 0.4, 0.2];
    for (at, wanted) in [
        ([-2.0, 2.0], [1.0; 3]),
        ([2.0, 2.0], orange),
        ([-2.0, -2.0], orange),
        ([2.0, -2.0], [1.0; 3]),
    ] {
        let picture = scene.draw(&solid(at, [1, 1]), &mut Budget::new());
        let picture = picture.expect("draws");
        assert_eq!(picture.bare, []);
        // The second goes over the first by what each is of white.
        let wanted = wanted.map(|part| part * part);
        near_to(&picture.pixels[0], wanted, 0.00002);
    }
}

/// A texture whose one image is at an address.
fn elsewhere(name: &str) -> Vec<Vec<u8>> {
    crate::raster::tests::support::texture_at(name, [1, 1], RGB, PNG, "https://example.com/a.png")
}

#[test]
fn a_texture_takes_from_the_budget_what_it_holds() {
    let side = 64;
    let textures = [texture("ramp", [64, 64], RGB, &[(PNG, RGB, &ramp(side))])];
    let blocks = sheeted(&[(2, SQUARE)], &paint(vec![Laid::new("ramp")]), &textures);
    let scene = parsed(&blocks);
    let shot = solid([0.0, 0.0], [21, 21]);
    let mut budget = Budget::new();
    let whole = scene.draw(&shot, &mut budget).expect("draws");
    // Only the picture is held in the end.
    let held = size_of_val(&whole.pixels[..]) as u64;
    assert_eq!(budget.bytes(), Budget::new().bytes() - held);
    let taken = Budget::new().samples() - budget.samples();
    // All its pixels are put in once, and halved six times.
    assert!(taken > 64 * 64 * 2);
    let of = |samples| Budget::new().drawing(samples);
    assert_eq!(scene.draw(&shot, &mut of(taken)), Ok(whole.clone()));
    for samples in [taken - 1, taken / 2, 64 * 64 * 2] {
        let refused = scene.draw(&shot, &mut of(samples));
        assert_eq!(refused, Err(Refused::TooLong), "{samples}");
    }
    // It is held beside whatever else the picture takes: four bytes a pixel, and
    // a third as much again for all its halves. The image it is made of, which is
    // three bytes a pixel, is not held on, but there has to be room for it.
    let least = |scene: &Scene<'_>| {
        let mut sizes = (1..1000).map(|step| step * 1000);
        let fits = sizes.find(|bytes| {
            let mut budget = Budget::of(*bytes, u64::MAX);
            let drawn = scene.draw(&shot, &mut budget);
            if let Err(why) = &drawn {
                assert_eq!((*why, budget.bytes()), (Refused::TooLarge, *bytes));
            }
            drawn.is_ok()
        });
        let staged = scene.stage(&shot, &mut Budget::new()).expect("stages");
        [staged.bytes(), fits.expect("a megabyte is enough")]
    };
    let bare = parsed(&sheeted(&[], &paint(Vec::new()), &[]));
    let ([held, room], [bare, _]) = (least(&scene), least(&bare));
    let sheet = 64 * 64 * 4 * 4 / 3;
    let more = held - bare;
    assert!((sheet..sheet + 64 * 8).contains(&more), "{more}");
    assert!(room > sheet + 64 * 64 * 3, "{room}");
}
