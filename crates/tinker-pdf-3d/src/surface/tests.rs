//! What one shader and several make of a place, held to the words of ECMA-363
//! 9.8.3 for each.

use super::*;
use crate::mode::{RenderMode, RenderStyle};
use crate::raster::tests::support::{self, group, model, moved, sheet, texture};
use crate::raster::tests::support::{Layer, Light, Matrix, Paint, HERE};
use crate::raster::tests::{above, drawn, near_to, parsed, plus, under, Vector, GROUND};
use crate::raster::Shot;
use crate::scene::{FogCurve, View};

/// Sheets that lie on one another, each a node with the shaders that draw it and
/// how high it is.
fn sheets(sheets: &[(&str, f32, &[&str])], paints: &[Paint<'_>]) -> Scene<'static> {
    let mut blocks = Vec::new();
    for (name, high, shaders) in sheets {
        blocks.push(model(name, &[("", moved([0.0, 0.0, *high]))], name));
        blocks.extend(sheet(name, 8.0, &[shaders]).blocks());
    }
    blocks.extend(paints.iter().flat_map(Paint::blocks));
    parsed(&blocks)
}

/// A shader of one colour that nothing lights.
fn plain<'p>(name: &'p str, colour: Vector, opacity: f32) -> Paint<'p> {
    let mut paint = Paint::new(name, colour.map(|part| part as f32));
    paint.lit = false;
    paint.opacity = opacity;
    paint
}

fn from_above(style: RenderStyle) -> Shot {
    above([0.0, 0.0], [5, 5], RenderMode::new(style))
}

/// What all of a picture is.
#[track_caller]
fn all(scene: &Scene<'_>, shot: &Shot, wanted: Vector) {
    let picture = drawn(scene, shot);
    assert!(picture.pixels.windows(2).all(|two| two[0] == two[1]));
    near_to(&picture.pixels[0], wanted, 0.00002);
}

fn times(one: Vector, other: Vector) -> Vector {
    std::array::from_fn(|part| one[part] * other[part])
}

const LOW: Vector = [0.5, 0.25, 0.75];
const HIGH: Vector = [0.25, 0.75, 0.375];

#[test]
fn a_shader_goes_into_the_picture_as_its_blend_says() {
    // 9.8.3.5, over another sheet and over nothing but the background. The alpha
    // counts only where the blend goes by it.
    type Leaves = fn(Vector) -> Vector;
    let rows: [(u32, Leaves); 4] = [
        (0x604, |behind| plus(behind, HIGH, 1.0)),
        (0x605, |behind| times(behind, HIGH)),
        (0x606, |behind| under(behind, HIGH, 0.25)),
        (0x607, |behind| under(behind, HIGH, 0.75)),
    ];
    for (blend, wanted) in rows {
        let mut paint = plain("high", HIGH, 0.25);
        paint.blend = blend;
        let paints = [plain("low", LOW, 1.0), paint];
        let two = sheets(&[("a", 0.0, &["low"]), ("b", 1.0, &["high"])], &paints);
        let one = sheets(&[("b", 1.0, &["high"])], &paints[1..]);
        let both = sheets(&[("b", 1.0, &["low", "high"])], &paints);
        for (scene, behind) in [(&one, GROUND), (&two, LOW), (&both, LOW)] {
            let whole = wanted(behind).map(|part| part.min(1.0));
            all(scene, &from_above(RenderStyle::Solid), whole);
        }
        // Seen through, there is so much less of each.
        let mut shot = from_above(RenderStyle::Transparent);
        shot.mode.opacity = 0.5;
        let half = |behind| under(behind, wanted(behind), 0.5);
        all(&one, &shot, half(GROUND));
        all(&two, &shot, half(under(GROUND, LOW, 0.5)));
        // The two shaders of one part are one thing, no more than whole.
        let whole = wanted(LOW).map(|part| part.min(1.0));
        all(&both, &shot, under(GROUND, whole, 0.5));
    }
}

#[test]
fn the_shaders_of_a_part_draw_one_after_another() {
    let mut glaze = plain("glaze", [0.5, 1.0, 0.75], 1.0);
    glaze.blend = 0x605;
    let paints = [plain("low", LOW, 0.5), plain("high", HIGH, 0.25), glaze];
    let low = under(GROUND, LOW, 0.5);
    let both = under(low, HIGH, 0.25);
    let glazed = [0.5, 1.0, 0.75];
    let rows: [(&[&str], Vector); 6] = [
        (&["low"], low),
        (&["low", "high"], both),
        (&["high", "low"], under(under(GROUND, HIGH, 0.25), LOW, 0.5)),
        (&["low", "high", "glaze"], times(both, glazed)),
        (
            &["low", "glaze", "high"],
            under(times(low, glazed), HIGH, 0.25),
        ),
        (
            &["high", "high"],
            under(under(GROUND, HIGH, 0.25), HIGH, 0.25),
        ),
    ];
    for (shaders, wanted) in rows {
        let scene = sheets(&[("a", 0.0, shaders)], &paints);
        all(&scene, &from_above(RenderStyle::Solid), wanted);
    }

    // Whatever lies before one that hides everything is not seen, and what lies
    // behind is not either.
    let paints = [plain("low", LOW, 0.5), plain("high", HIGH, 1.0)];
    let scene = sheets(
        &[("b", 1.0, &["low", "high"]), ("a", 0.0, &["low"])],
        &paints,
    );
    all(&scene, &from_above(RenderStyle::Solid), HIGH);
    let scene = sheets(
        &[("b", 1.0, &["high", "low"]), ("a", 0.0, &["high"])],
        &paints,
    );
    all(
        &scene,
        &from_above(RenderStyle::Solid),
        under(HIGH, LOW, 0.5),
    );
}

#[test]
fn what_is_before_a_shader_is_seen_where_that_lets_it_through() {
    // By how opaque it is, by a test its alpha may not pass, by the alpha of its
    // corners and by the way it is blended.
    let mut thin = plain("high", HIGH, 0.25);
    let mut tested = plain("high", HIGH, 1.0);
    tested.test = Some((0x611, 0.5));
    let mut cornered = plain("high", LOW, 1.0);
    cornered.by_corner = true;
    let mut added = plain("high", HIGH, 1.0);
    added.blend = 0x604;
    thin.passes = u32::MAX;
    for (paint, wanted) in [
        (plain("high", HIGH, 1.0), HIGH),
        (thin, under(LOW, HIGH, 0.25)),
        (tested, LOW),
        (cornered, under(LOW, HIGH, 0.75)),
        (added, plus(LOW, HIGH, 1.0).map(|part| part.min(1.0))),
    ] {
        let mut mesh = sheet("a", 8.0, &[&["low", "high"]]);
        let [red, green, blue] = HIGH.map(|part| part as f32);
        mesh.colours = vec![[red, green, blue, 0.75]; 3];
        let mut blocks = vec![model("a", &[("", HERE)], "a")];
        blocks.extend(mesh.blocks());
        blocks.extend(plain("low", LOW, 1.0).blocks());
        blocks.extend(paint.blocks());
        let scene = parsed(&blocks);
        all(&scene, &from_above(RenderStyle::Solid), wanted);
    }
}

#[test]
fn a_shader_draws_where_its_alpha_passes_its_test() {
    // 9.8.3.4: whether an alpha is drawn that is less than what it is held to,
    // that is it, and that is more.
    let rows = [
        (0x610, [false, false, false]),
        (0x611, [true, false, false]),
        (0x612, [false, false, true]),
        (0x613, [false, true, false]),
        (0x614, [true, false, true]),
        (0x615, [true, true, false]),
        (0x616, [false, true, true]),
        (0x617, [true, true, true]),
    ];
    for (test, drawn) in rows {
        for (opacity, drawn) in [0.25, 0.5, 0.75].into_iter().zip(drawn) {
            // Whichever way it goes into the picture.
            for (blend, wanted) in [
                (0x606, under(GROUND, HIGH, f64::from(opacity))),
                (0x605, times(GROUND, HIGH)),
            ] {
                let mut paint = plain("high", HIGH, opacity);
                paint.test = Some((test, 0.5));
                paint.blend = blend;
                let scene = sheets(&[("a", 0.0, &["high"])], &[paint]);
                let wanted = if drawn { wanted } else { GROUND };
                all(&scene, &from_above(RenderStyle::Solid), wanted);
                // How much a mode lets through is no part of what is tested.
                let mut shot = from_above(RenderStyle::Transparent);
                shot.mode.opacity = 0.5;
                all(&scene, &shot, under(GROUND, wanted, 0.5));
            }
        }
    }
    // One that passes says no more of what is behind than one without a test.
    let mut paint = plain("high", HIGH, 1.0);
    paint.test = Some((0x612, 0.5));
    let paints = [plain("low", LOW, 1.0), paint];
    let scene = sheets(&[("a", 0.0, &["low"]), ("b", 1.0, &["high"])], &paints);
    all(&scene, &from_above(RenderStyle::Solid), HIGH);
}

#[test]
fn a_corners_colours_stand_for_its_materials() {
    // The first of them for the diffuse colour, with an alpha that thins the
    // whole, and the second for the specular one.
    let way = [0.6, 0.0, 0.8];
    let mut at: Matrix = HERE;
    for (row, part) in [[0.8, 0.0, -0.6], [0.0, 1.0, 0.0], way].iter().enumerate() {
        for (column, part) in part.iter().enumerate() {
            at[row * 4 + column] = *part as f32;
        }
    }
    let mut light = Light::new("sun", 1, at);
    light.shines = true;
    let mut mesh = sheet("sheet", 8.0, &[&["paint"]]);
    // Each a straight line along one of the axes.
    mesh.colours = vec![
        [0.0, 0.25, 0.5, 1.0],
        [1.0, 0.25, 0.5, 0.5],
        [0.0, 0.75, 0.5, 1.0],
    ];
    mesh.highlights = vec![[0.5, 0.0, 0.25, 0.0]; 3];
    let mut paint = Paint::new("paint", [1.0; 3]);
    (paint.reflectivity, paint.opacity) = (1.0 / 128.0, 0.75);
    paint.emissive = [0.125; 3];
    let of = |paint: &Paint<'_>| {
        let mut blocks = vec![model("sheet", &[("", HERE)], "sheet")];
        blocks.extend(mesh.blocks());
        blocks.extend(light.blocks());
        blocks.extend(paint.blocks());
        parsed(&blocks)
    };
    // Straight down, halfway to a light whose cosine is four fifths, the cosine
    // is this.
    let half = (0.9f64).sqrt();
    let shot = above([0.0, 0.0], [21, 21], RenderMode::new(RenderStyle::Solid));
    for (by_corner, lit) in [(true, true), (true, false), (false, true)] {
        (paint.by_corner, paint.lit) = (by_corner, lit);
        let picture = drawn(&of(&paint), &shot);
        for (at, colour) in picture.pixels.iter().enumerate() {
            let x = ((at % 21) as f64 + 0.5 - 10.5) / 10.0;
            let y = (10.5 - (at / 21) as f64 - 0.5) / 10.0;
            let [x, y] = [x, y].map(|at| (at + 4.0) / 16.0);
            let (diffuse, specular, alpha) = if by_corner {
                let diffuse = [x, 0.25 + 0.5 * y, 0.5];
                (diffuse, [0.5, 0.0, 0.25], 1.0 - 0.5 * x)
            } else {
                ([1.0; 3], [0.0; 3], 1.0)
            };
            let own = if lit {
                let sum = plus([0.125; 3], diffuse, 0.8);
                plus(sum, specular, half)
            } else {
                diffuse
            };
            let own = own.map(|part| part.min(1.0));
            near_to(colour, under(GROUND, own, 0.75 * alpha), 0.0002);
        }
    }
}

#[test]
fn a_view_draws_its_passes_one_after_another() {
    // A sheet that hangs from a group, and one beside it, each of a shader for
    // the first pass and one for the second.
    let mut first = plain("first", LOW, 0.5);
    let mut second = plain("second", HIGH, 0.25);
    (first.passes, second.passes) = (0b01, 0b10);
    let mut blocks = vec![
        group("holder", &[("", moved([1.0, 0.0, 0.0]))]),
        model("held", &[("holder", moved([-9.0, 0.0, 0.0]))], "sheet"),
        model("free", &[("", moved([24.0, 0.0, 0.0]))], "sheet"),
    ];
    blocks.extend(sheet("sheet", 8.0, &[&["second", "first"]]).blocks());
    blocks.extend(first.blocks());
    blocks.extend(second.blocks());
    let scene = parsed(&blocks);
    let [one, two] = [(LOW, 0.5), (HIGH, 0.25)];
    let laid = |colours: &[(Vector, f64)]| {
        let laid = colours.iter();
        laid.fold(GROUND, |behind, (own, opacity)| {
            under(behind, *own, *opacity)
        })
    };
    let (both, none) = (laid(&[one, two]), GROUND);
    let world = "";
    let (once, twice, after) = ([world], [world, world], ["holder", world]);
    let rows: [(Option<&[&str]>, Vector, Vector); 9] = [
        // No view: every shader once, in the order of the list.
        (None, laid(&[two, one]), laid(&[two, one])),
        (Some(&once), laid(&[one]), laid(&[one])),
        // Pass by pass, and in each whatever is for it.
        (Some(&twice), both, both),
        (Some(&["holder"]), laid(&[one]), none),
        (Some(&["held", "free"]), laid(&[one]), laid(&[two])),
        (Some(&["free", "holder"]), laid(&[two]), laid(&[one])),
        (Some(&after), both, laid(&[two])),
        // What no node has for a name is the world, as the default node is.
        (Some(&["nobody"]), laid(&[one]), laid(&[one])),
        (Some(&[]), none, none),
    ];
    for (passes, held, free) in rows {
        for (at, wanted) in [(-8.0, held), (24.0, free)] {
            let mut shot = above([at, 0.0], [5, 5], RenderMode::new(RenderStyle::Solid));
            shot.view = passes.map(|passes| View {
                passes: passes.iter().map(|name| Name::from(*name)).collect(),
                fog: None,
            });
            println!("{passes:?}, at {at}");
            all(&scene, &shot, wanted);
        }
    }

    // A box, which has nothing within here, is there where a pass draws the
    // model, whatever its shaders are for, and nothing is where none does.
    let mode = RenderMode::new(RenderStyle::TransparentBoundingBox);
    let mut wide = above([-8.0, 0.0], [5, 5], mode);
    wide.mode.face_colour = Some(HIGH);
    for (root, drawn) in [("holder", true), ("free", false)] {
        wide.view = Some(View {
            passes: vec![Name::from(root)],
            fog: None,
        });
        let wanted = if drawn {
            under(GROUND, HIGH, 0.5)
        } else {
            GROUND
        };
        all(&scene, &wide, wanted);
    }
}

#[test]
fn a_view_has_as_many_passes_as_a_shader_has_bits() {
    // The shader is for the last of its bits, and a pass past it is for none.
    let mut paint = plain("paint", HIGH, 1.0);
    paint.passes = 1 << 31;
    let scene = sheets(&[("a", 0.0, &["paint"])], &[paint]);
    for (passes, wanted) in [(31, GROUND), (32, HIGH), (1000, HIGH)] {
        let mut shot = from_above(RenderStyle::Solid);
        shot.view = Some(View {
            passes: vec![Name::default(); passes],
            fog: None,
        });
        all(&scene, &shot, wanted);
    }
}

#[test]
fn fog_is_before_what_a_surface_adds() {
    // Half of it is left, fifty away: what a surface hides is as much fog as it
    // hides, and one that only adds or multiplies hides as much of each colour
    // as it multiplies away.
    let fog = Fog {
        curve: FogCurve::Linear,
        colour: [1.0, 0.0, 0.5, 1.0],
        near: 25.0,
        far: 75.0,
    };
    let grey = [1.0, 0.0, 0.5];
    let mixed = |colour| under(grey, colour, 0.5);
    let rows: [(u32, Vector); 3] = [
        (0x606, under(GROUND, mixed(HIGH), 0.25)),
        (0x604, plus(GROUND, HIGH, 0.5)),
        (0x605, {
            let hides = HIGH.map(|part| 1.0 - part);
            plus(times(GROUND, HIGH), times(hides, grey), 0.5)
        }),
    ];
    for (blend, wanted) in rows {
        let mut paint = plain("paint", HIGH, 0.25);
        paint.blend = blend;
        let scene = sheets(&[("a", 0.0, &["paint"])], &[paint]);
        let mut shot = from_above(RenderStyle::Solid);
        shot.view = Some(View {
            passes: vec![Name::default()],
            fog: Some(fog),
        });
        all(&scene, &shot, wanted);
        // It is not before what a mode draws in one colour of its own.
        let mut flat = shot.clone();
        flat.mode = RenderMode::new(RenderStyle::Illustration);
        flat.mode.face_colour = Some(LOW);
        all(&scene, &flat, LOW);
        // And a mode that is seen through thins it with the surface.
        shot.mode = RenderMode::new(RenderStyle::Transparent);
        shot.mode.opacity = 0.5;
        all(&scene, &shot, under(GROUND, wanted, 0.5));
    }
}

#[test]
fn a_colour_takes_a_sample_for_each_thing_it_is_made_of() {
    // Of the lights only what they light, and of the pixels each once: the sheet
    // is one face.
    let shot = from_above(RenderStyle::Solid);
    let pixels = 25;
    let taken = |shaders: &[&str], lamps: u64, layers: u32, lit: bool| {
        let parts = [shaders];
        let mut mesh = sheet("a", 8.0, &parts);
        mesh.layers = vec![(2, vec![[0.5; 4]; 3])];
        let mut paint = Paint::new("paint", HIGH.map(|part| part as f32));
        (paint.lit, paint.opacity) = (lit, 0.5);
        paint.layers = (0..layers)
            .map(|channel| Layer {
                channel,
                ..Layer::new("grey")
            })
            .collect();
        let mut blocks = vec![model("a", &[("", HERE)], "a")];
        blocks.extend(mesh.blocks());
        blocks.extend(paint.blocks());
        let image = support::plain([1, 1], 1, &[128]);
        blocks.extend(texture("grey", [1, 1], 0x0E, &[(2, 0x0E, &image)]));
        for lamp in 0..lamps {
            let name = format!("lamp {lamp}");
            blocks.extend(Light::new(&name, 2, moved([0.0, 0.0, 9.0])).blocks());
        }
        // With none of what a pixel has for nothing.
        let mut budget = Budget::new().free(0);
        let staged = parsed(&blocks).stage(&shot, &mut budget);
        assert_eq!(staged.expect("draws").bare, []);
        Budget::new().samples() - budget.samples()
    };
    let one = taken(&["paint"], 0, 1, true);
    assert_eq!(taken(&["paint"], 3, 1, true), one + 3 * pixels);
    assert_eq!(taken(&["paint"], 3, 1, false), one);
    assert_eq!(taken(&["paint"], 0, 4, true), one + 3 * pixels);
    // A shader is asked for once besides, for the part that it draws.
    let two = taken(&["paint", "paint"], 2, 1, true);
    assert_eq!(two, one + 1 + (2 + 1 + 1 + 2) * pixels);
}
