//! Scenes cut open, held to planes and to rays of the tests' own.

use super::Section;
use crate::budget::{Budget, MAX_DECODED_BYTES, MAX_DRAWN_SAMPLES};
use crate::clod::Mesh;
use crate::raster::cut::{met, Plane};
use crate::raster::marks::Mark;
use crate::raster::tests::support::{
    cube, model, model_from, moved, sheet, view_of, Paint, Set, HERE,
};
use crate::raster::tests::{
    above, drawn, of_blocks, parsed, scene, under, Block, Eye, Lines, Truth, Vector, BLOCKS, EDGE,
    GROUND, SIZE,
};
use crate::raster::{sixteen, Seen, Shot, Viewpoint};
use crate::scene::{Refused, Shape};
use crate::{NodeOverride, RenderMode, RenderStyle};

/// A plane through a place with these turns.
#[track_caller]
fn cut(centre: Vector, turns: [Option<f64>; 3]) -> Section {
    Section::new(centre, turns).expect("a plane")
}

/// The same with a square and with lines.
#[track_caller]
fn shown(centre: Vector, turns: [Option<f64>; 3], opacity: f64) -> Section {
    let mut section = cut(centre, turns);
    section.square = Some(([0.75, 0.86, 1.0], opacity));
    section.lines = Some([0.0, 1.0, 0.0]);
    section
}

#[track_caller]
fn close(axes: [Vector; 3], wanted: [Vector; 3]) {
    let parts = axes.as_flattened().iter().zip(wanted.as_flattened());
    for (part, wanted) in parts {
        assert!(
            (part - wanted).abs() < 1e-15,
            "{axes:?}, and not {wanted:?}"
        );
    }
}

/// How wide the box round some blocks is, from corner to corner.
fn across(blocks: &[Block]) -> f64 {
    let corners = || {
        blocks
            .iter()
            .flat_map(|own| (0..8).map(|at| own.corner(at)))
    };
    let sides = [0, 1, 2].map(|axis| {
        let along = || corners().map(|corner| corner[axis]);
        along().fold(f64::MIN, f64::max) - along().fold(f64::MAX, f64::min)
    });
    sides.iter().map(|side| side * side).sum::<f64>().sqrt()
}

/// A picture of the blocks from a place, in perspective and not.
fn shots(eye: &Eye) -> [Shot; 2] {
    [(true, 86.0), (false, 13.0)].map(|(perspective, scale)| {
        let mut shot = Shot::new(SIZE, eye.viewpoints()[0]);
        shot.perspective = perspective;
        shot.scale = scale;
        shot.background = GROUND;
        shot
    })
}

const CUBE: Block = Block {
    turn: [1.0, 0.0],
    size: 1.0,
    at: [0.0; 3],
};

#[test]
fn a_cut_cube_shows_its_inside() {
    // The five views of ISO 32000-1 13.6.4.6: a cube round the origin, whole, and
    // cut by a plane that stands across the first axis, has gone by so many
    // degrees about the second, then about the third, or about both, each by the
    // right hand. Half the root of three is the cosine of thirty degrees.
    let c = 0.75f64.sqrt();
    let [x, y, z] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    let views = [
        None,
        Some(([0.0, 0.0], [x, y, z])),
        Some(([-30.0, 0.0], [[c, 0.0, 0.5], y, [-0.5, 0.0, c]])),
        Some(([0.0, 30.0], [[c, 0.5, 0.0], [-0.5, c, 0.0], z])),
        Some((
            [-30.0, 30.0],
            [[0.75, 0.5 * c, 0.5], [-0.5, c, 0.0], [-0.5 * c, -0.25, c]],
        )),
    ];
    let scene = scene(&[CUBE], 3);
    let mut seen = Vec::new();
    for view in views {
        let section = view.map(|([second, third], axes)| {
            let section = shown([0.0; 3], [None, Some(second), Some(third)], 0.35);
            close(section.axes, axes);
            section
        });
        // From the side that is cut away, and from the other.
        for from in [[4.0, -6.0, 3.0], [-4.0, -5.0, 4.0]] {
            let eye = Eye::new(from, [0.0; 3]);
            for mut shot in shots(&eye) {
                shot.sections = section.into_iter().collect();
                let mut truth = Truth::new(&[CUBE], 3, eye, &shot);
                // The diagonal of a cube two wide.
                truth.wide = 12.0f64.sqrt();
                let picture = drawn(&scene, &shot);
                truth.holds(&picture, 7);
                assert!(!seen.contains(&picture));
                seen.push(picture);
            }
        }
    }
}

#[test]
fn a_plane_has_two_turns_one_after_the_other() {
    let [x, y, z] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    let [less_x, less_y, less_z] = [x, y, z].map(|axis: Vector| axis.map(|part| -part));
    let (none, right) = (None, Some(90.0));
    let (still, back) = (Some(0.0), Some(-90.0));
    // By the right hand a turn about the first axis takes the second to the
    // third, one about the second the third to the first, and one about the third
    // the first to the second.
    for (turns, axes) in [
        ([none, still, still], [x, y, z]),
        ([still, none, still], [y, z, x]),
        ([still, still, none], [z, x, y]),
        ([none, right, still], [less_z, y, x]),
        ([none, right, right], [less_z, less_x, y]),
        ([right, none, still], [z, less_y, x]),
        ([right, none, right], [z, x, y]),
        ([right, right, none], [less_y, less_z, x]),
        ([back, still, none], [y, x, less_z]),
    ] {
        let section = cut([1.0, 2.0, 3.0], turns);
        close(section.axes, axes);
        assert_eq!(section.centre, [1.0, 2.0, 3.0]);
        assert_eq!((section.square, section.lines), (None, None));
    }

    let nowhere = [f64::NAN, f64::INFINITY];
    for turns in [
        [none; 3],
        [still; 3],
        [none, none, still],
        [none, still, Some(nowhere[0])],
        [none, Some(nowhere[1]), still],
    ] {
        assert_eq!(Section::new([0.0; 3], turns), None, "{turns:?}");
    }
    for part in nowhere {
        assert_eq!(Section::new([0.0, part, 0.0], [none, still, still]), None);
    }
}

#[test]
fn whatever_a_mode_draws_is_cut() {
    use RenderStyle as Style;
    let own = Some((None, [1.0, 0.5]));
    let flat = |opacity| Some((Some([0.2, 0.9, 0.4]), [opacity; 2]));
    let line = |lines| Some((lines, Some(EDGE), [1.0; 2]));
    let rows = [
        (Style::Solid, own, None),
        (Style::SolidWireframe, own, line(Lines::All)),
        (Style::Transparent, Some((None, [0.4, 0.2])), None),
        (
            Style::TransparentBoundingBoxOutline,
            flat(0.4),
            line(Lines::Twelve),
        ),
        (Style::Wireframe, None, line(Lines::All)),
        (
            Style::ShadedWireframe,
            None,
            Some((Lines::All, None, [1.0, 0.5])),
        ),
        (
            Style::HiddenWireframe,
            Some((Some(GROUND), [1.0; 2])),
            line(Lines::All),
        ),
        (Style::Vertices, None, line(Lines::Corners)),
        // Nothing marks a cut as an outline but the lines of its section.
        (Style::Illustration, flat(1.0), line(Lines::From(45.0))),
    ];
    // Two planes that meet in the first box, and one line is cut by the other.
    let mut sections = [
        shown([0.6, -0.4, 0.2], [None, Some(-30.0), Some(20.0)], 0.35),
        cut([0.1, -0.6, 0.55], [Some(-15.0), Some(25.0), None]),
    ];
    let eye = Eye::new([4.0, -6.0, 3.0], [0.4, -0.5, 0.2]);
    for (style, faces, lines) in rows {
        let boxes = style == Style::TransparentBoundingBoxOutline;
        let scene = parsed(&of_blocks(&BLOCKS, 3, [1.0, 0.5], boxes));
        // What is behind a line that is seen through is not the rays' to say.
        let clear = style == Style::ShadedWireframe;
        sections[0].square = (!clear).then_some(([0.75, 0.86, 1.0], 0.35));
        for mut shot in shots(&eye) {
            shot.mode = RenderMode::new(style);
            shot.mode.edge_colour = EDGE;
            shot.mode.face_colour = Some([0.2, 0.9, 0.4]);
            shot.mode.opacity = 0.4;
            shot.sections = sections.to_vec();
            let mut truth = Truth::new(&BLOCKS, 3, eye, &shot);
            (truth.faces, truth.lines) = (faces, lines);
            truth.wide = across(&BLOCKS);
            println!("{style:?}, {}", shot.perspective);
            truth.holds(&drawn(&scene, &shot), 5);
        }
    }
}

#[test]
fn a_square_is_there_whole_and_hides_what_is_behind_it() {
    // Two that go through one another and through the boxes, one of which is seen
    // through. Neither cuts the other, and each is hidden by what is before it.
    let wide = across(&BLOCKS);
    let scene = scene(&BLOCKS, 3);
    for (from, first, second) in [
        ([4.0, -6.0, 3.0], 1.0, 0.25),
        ([-4.0, 4.0, 5.0], 0.5, 1.0),
        ([-4.0, -6.0, -3.0], 0.5, 0.25),
    ] {
        let eye = Eye::new(from, [0.4, -0.5, 0.2]);
        for mut shot in shots(&eye) {
            shot.scale *= 0.75;
            shot.sections = vec![
                shown([0.6, -0.4, 0.2], [None, Some(-30.0), Some(20.0)], first),
                shown([0.5, -0.6, 0.7], [Some(-15.0), Some(25.0), None], second),
            ];
            let colour = Some(([0.5, 0.0, 0.25], second));
            (shot.sections[1].square, shot.sections[1].lines) = (colour, None);
            let mut truth = Truth::new(&BLOCKS, 3, eye, &shot);
            truth.wide = wide;
            truth.holds(&drawn(&scene, &shot), 7);
        }
    }
}

#[test]
fn what_lies_in_a_plane_stays_and_does_not_flicker() {
    // The planes of two sides of a box that is turned by an angle no number has
    // whole, of the one that is farthest to the side that is cut away and of the
    // one across from it, which is then all there is left.
    let block = [BLOCKS[0]];
    let turn = 0.6f64.atan2(0.8).to_degrees();
    let turned = scene(&block, 3);
    for (side, sign) in [(1, 1.0), (0, -1.0)] {
        let centre = [0, 1, 2].map(|axis| block[0].at[axis] + [0.8, 0.6, 0.0][axis] * sign);
        for from in [[6.0, 1.5, 3.0], [-5.0, -4.5, 2.0], [1.5, 6.0, 0.5]] {
            let eye = Eye::new(from, block[0].at);
            for mut shot in shots(&eye) {
                shot.sections = vec![shown(centre, [None, Some(0.0), Some(turn)], 0.35)];
                let mut truth = Truth::new(&block, 3, eye, &shot);
                truth.wide = across(&block);
                println!("the side {side} from {from:?}, {}", shot.perspective);
                truth.holds(&drawn(&turned, &shot), 7);
            }
        }
    }

    // A long way from the origin a file's numbers are farther apart, and this
    // side is a little beyond the plane that goes through where it should be.
    let at = [100_000.1f32, 0.0, 0.0];
    assert!(f64::from(at[0]) - 100_000.1 > 0.001);
    let far = Block {
        at: at.map(f64::from),
        ..CUBE
    };
    let scene = scene(&[far], 3);
    let from = [100_004.0, -6.0, 3.0];
    for mut shot in shots(&Eye::new(from, far.at)) {
        let whole = drawn(&scene, &shot);
        let mut of = |place: f64| {
            shot.sections = vec![cut([place, 0.0, 0.0], [None, Some(0.0), Some(0.0)])];
            drawn(&scene, &shot)
        };
        assert_eq!(of(100_001.1), whole);
        assert_ne!(of(100_001.0), whole);
    }
}

#[test]
fn a_square_is_before_its_plane_however_near_it_is_seen() {
    // A sheet that lies a little beyond the plane it should be in, on a picture
    // of much of it and on one whose pixels are less wide than that is. Who looks
    // into what is cut open sees the square, and from the other side the sheet is
    // before it.
    let high = 4e-6;
    let mut blocks = vec![model("sheet", &[("", moved([0.0, 0.0, high]))], "sheet")];
    blocks.extend(sheet("sheet", 8.0, &[&["sheet"]]).blocks());
    let [red, blue] = [[1.0, 0.0, 0.0], [0.0, 0.0, 1.0]];
    let mut paint = Paint::new("sheet", red.map(|part| part as f32));
    paint.lit = false;
    blocks.extend(paint.blocks());
    let scene = parsed(&blocks);
    let mut section = cut([0.0; 3], [Some(0.0), Some(0.0), None]);
    section.square = Some((blue, 1.0));
    let [x, y, z] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    let below = Viewpoint::new(x, y, z, [0.0, 0.0, -50.0]);
    for nearer in [1.0, 5000.0] {
        let mut shot = above([0.0, 0.0], [9, 9], RenderMode::new(RenderStyle::Solid));
        shot.scale *= nearer;
        shot.sections = vec![section];
        for (from, wanted) in [(shot.viewpoint, blue), (below, red)] {
            shot.viewpoint = from;
            let picture = drawn(&scene, &shot);
            assert_eq!(picture.pixels, [wanted.map(sixteen); 81], "{nearer}");
        }
    }
}

/// The pixel of [`above`]'s in which a place is, ten to a unit round a middle.
fn at(picture: &crate::Picture, middle: [f64; 2], [x, y]: [f64; 2]) -> [u16; 3] {
    let [width, height] = picture.size.map(f64::from);
    let column = width / 2.0 + (x - middle[0]) * 10.0;
    let row = height / 2.0 - (y - middle[1]) * 10.0;
    picture.pixels[row as usize * picture.size[0] as usize + column as usize]
}

#[test]
fn a_section_marks_lines_and_points() {
    const LINE: Vector = [1.0, 0.0, 0.0];
    const POINT: Vector = [0.0, 0.0, 1.0];
    const MARK: Vector = [0.0, 1.0, 0.0];
    let set = |name, positions: &[[f32; 3]], lines: &[[u32; 2]]| Set {
        name,
        positions: positions.to_vec(),
        lines: lines.to_vec(),
        shader: name,
    };
    let sets = [
        set("line", &[[-3.0, -1.0, 0.0], [1.0, 2.0, 1.0]], &[[0, 1]]),
        set("point", &[[-2.0, 2.0, 0.5], [2.0, -2.0, 0.5]], &[]),
    ];
    let mut blocks = Vec::new();
    for (set, colour) in sets.iter().zip([LINE, POINT]) {
        blocks.push(model_from(set.name, &[("", HERE)], set.name, 1));
        blocks.extend(set.blocks());
        let mut paint = Paint::new(set.name, colour.map(|part| part as f32));
        paint.lit = false;
        blocks.extend(paint.blocks());
    }
    let scene = parsed(&blocks);

    // The middle of the half of the line with the lower end, of all of it and of
    // the other half; beside its middle, where the round end is of a line that
    // ends there; and the two points: in the middle of each, and beside that,
    // where a point is and no mark, which is half as wide.
    let places = [
        [-2.0, -0.25],
        [-1.0, 0.5],
        [0.0, 1.25],
        [-0.9, 0.5],
        [-2.0, 2.0],
        [-2.0, 1.7],
        [2.0, -2.0],
        [2.0, -1.7],
    ];
    let none = GROUND;
    let whole = [LINE, LINE, LINE, LINE, POINT, POINT, POINT, POINT];
    // Two planes across the first axis, of which one goes through the line's
    // middle and one through a point; one that both points lie in; and one that
    // the whole line does, which goes up by one where it goes along by three.
    let across = |at| cut([at, 0.0, 0.0], [None, Some(0.0), Some(0.0)]);
    let level = cut([0.0, 0.0, 0.5], [Some(0.0), Some(0.0), None]);
    let root = 10.0f64.sqrt();
    let mut along = cut([-3.0, -1.0, 0.0], [Some(0.0), Some(0.0), None]);
    along.axes = [
        [0.0, -1.0 / root, 3.0 / root],
        [1.0, 0.0, 0.0],
        [0.0, 3.0 / root, 1.0 / root],
    ];
    let rows = [
        (None, whole, whole),
        (
            Some(across(-1.0)),
            [LINE, LINE, none, LINE, POINT, POINT, none, none],
            [LINE, MARK, none, MARK, POINT, POINT, none, none],
        ),
        (
            Some(across(2.0)),
            whole,
            [LINE, LINE, LINE, LINE, POINT, POINT, MARK, POINT],
        ),
        (
            Some(level),
            [LINE, LINE, none, LINE, POINT, POINT, POINT, POINT],
            [LINE, MARK, none, MARK, MARK, POINT, MARK, POINT],
        ),
        (
            Some(along),
            // The point above the line is under the plane there, and the one
            // below it is over that.
            [LINE, LINE, LINE, LINE, POINT, POINT, none, none],
            [MARK, MARK, MARK, MARK, POINT, POINT, none, none],
        ),
    ];
    for (section, plain, marked) in rows {
        for (wanted, colour) in [(plain, None), (marked, Some(MARK))] {
            let mode = RenderMode::new(RenderStyle::Solid);
            let mut shot = above([0.05, 0.05], [120, 60], mode);
            shot.sections = section.into_iter().collect();
            for section in &mut shot.sections {
                section.lines = colour;
            }
            let picture = drawn(&scene, &shot);
            for (place, wanted) in places.into_iter().zip(wanted) {
                let found = at(&picture, [0.05, 0.05], place);
                assert_eq!(found, wanted.map(sixteen), "{section:?}, at {place:?}");
            }
        }
    }
}

#[test]
fn a_plane_meets_a_face_in_a_line_or_not_at_all() {
    // One a unit above the ground, of which what is under it is kept. It is a
    // quarter out of its place, and what is no farther from that lies in it.
    let plane = Plane {
        normal: [0.0, 0.0, -1.0],
        offset: 1.25,
    };
    let (low, high) = ([0.0, 0.0, 0.0], [0.0, 0.0, 2.0]);
    let level = |x: f64, y: f64, high: f64| [x, y, 1.0 + high];
    let [within, beside, over] = [level(4.0, 0.0, 0.2), level(0.0, 4.0, -0.2), high];
    let half = |one: Vector, other: Vector| [0, 1, 2].map(|axis| (one[axis] + other[axis]) / 2.0);
    let (left, right) = ([-4.0, 0.0, 0.0], [4.0, 8.0, 0.0]);
    let rows: [(&[Vector], _); 14] = [
        (&[low, left, right], None),
        (&[over, level(3.0, 3.0, 0.3), level(0.0, 3.0, 0.5)], None),
        // Touched by a corner, from either side of it.
        (&[within, left, low], None),
        (&[over, level(3.0, 3.0, 0.5), within], None),
        // All of it in the plane, which those round it are cut by.
        (&[within, beside, level(0.0, 0.0, 0.0)], None),
        // By a side, by a corner and what is across from that, and by two sides.
        (&[within, beside, low], Some([within, beside])),
        (&[over, within, beside], Some([within, beside])),
        (&[high, within, low], Some([within, level(0.0, 0.0, 0.0)])),
        (
            &[left, high, right],
            Some([half(left, high), half(high, right)]),
        ),
        // A line is met in a place, or is in the plane, and so is a point.
        (&[left, high], Some([half(left, high); 2])),
        (&[left, within], Some([within; 2])),
        (&[within, beside], Some([within, beside])),
        (&[within], Some([within; 2])),
        (&[low], None),
    ];
    for (corners, wanted) in rows {
        // From whichever corner on, and either way round.
        for first in 0..corners.len() {
            let mut turned = corners.to_vec();
            turned.rotate_left(first);
            for _ in 0..2 {
                let mut found = met(&turned, &plane, 0.25);
                if let (Some([from, to]), Some(wanted)) = (&mut found, wanted) {
                    if *from != wanted[0] {
                        std::mem::swap(from, to);
                    }
                }
                assert_eq!(found, wanted, "{turned:?}");
                turned.reverse();
            }
        }
    }
}

#[test]
fn a_part_that_is_not_drawn_has_no_lines() {
    // A square of two faces, each a part of its own, of which the view's only
    // pass has the one that is to the right and below. The plane cuts both.
    let mut mesh = sheet("square", 8.0, &[&["drawn"], &["not"]]);
    mesh.positions = [[-4.0, -4.0], [4.0, -4.0], [4.0, 4.0], [-4.0, 4.0]]
        .map(|[x, y]| [x, y, 0.0])
        .to_vec();
    mesh.faces = vec![([0, 1, 2], 0, 0), ([0, 2, 3], 0, 1)];
    let mut blocks = vec![model("square", &[("", HERE)], "square")];
    blocks.extend(mesh.blocks());
    let [red, mark] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
    for (name, passes) in [("drawn", 0b01), ("not", 0b10)] {
        let mut paint = Paint::new(name, red.map(|part| part as f32));
        (paint.lit, paint.passes) = (false, passes);
        blocks.extend(paint.blocks());
    }
    let no_fog = (0, [0.0; 4], [1.0, 2.0]);
    blocks.extend(view_of("view", &[("", HERE)], &[""], no_fog));
    let scene = parsed(&blocks);
    let mut shot = above([0.0, 0.0], [90, 90], RenderMode::new(RenderStyle::Solid));
    shot.view = Some(scene.views.get("view").clone());
    let mut section = cut([0.0; 3], [None, Some(0.0), Some(0.0)]);
    section.lines = Some(mark);
    shot.sections = vec![section];
    let picture = drawn(&scene, &shot);
    let places = [[0.05, -2.0], [-0.5, -2.0], [0.05, 2.0], [-0.5, 2.0]];
    let found = places.map(|place| at(&picture, [0.0; 2], place));
    assert_eq!(found, [mark, red, GROUND, GROUND].map(sixteen_of));
}

/// A colour as a picture has it.
fn sixteen_of(colour: Vector) -> [u16; 3] {
    colour.map(sixteen)
}

#[test]
fn a_square_is_as_wide_as_all_there_is() {
    // A box one wide, one that the file has no side of drawn, and one there is
    // nothing of in a pass of the view that is shown. The box round all of them
    // goes from half before the origin to 5.5, 3.5 and 0.5 beyond it.
    let of = |name, by, sides| model_from(name, &[("", moved(by))], "box", sides);
    let mut blocks = vec![
        of("here", [0.0; 3], 3),
        of("unseen", [5.0, 0.0, 0.0], 0),
        of("elsewhere", [0.0, 3.0, 0.0], 3),
    ];
    blocks.extend(cube("box", 1.0, &[&["paint"]]).blocks());
    let mut paint = Paint::new("paint", [1.0, 0.0, 0.0]);
    paint.lit = false;
    blocks.extend(paint.blocks());
    let no_fog = (0, [0.0; 4], [1.0, 2.0]);
    blocks.extend(view_of("view", &[("", HERE)], &["here"], no_fog));
    let scene = parsed(&blocks);
    let half = (36.0f64 + 16.0 + 1.0).sqrt() / 2.0;

    let mut shot = above([1.0, 1.0], [100, 100], RenderMode::new(RenderStyle::Solid));
    let mut section = cut([1.0, 1.0, 0.25], [Some(0.0), Some(0.0), None]);
    section.square = Some(([0.0, 0.0, 1.0], 0.5));
    shot.sections = vec![section];
    shot.view = Some(scene.views.get("view").clone());
    let picture = drawn(&scene, &shot);
    let over = |colour| under(colour, [0.0, 0.0, 1.0], 0.5).map(sixteen);
    let ends = [half - 0.1, half + 0.1];
    for turn in [[1.0, 0.0], [0.0, 1.0], [-1.0, 0.0], [0.0, -1.0]] {
        let found = ends.map(|far| {
            let place = turn.map(|way| 1.0 + far * way);
            at(&picture, [1.0, 1.0], place)
        });
        assert_eq!(found, [over(GROUND), GROUND.map(sixteen)], "{turn:?}");
    }
    // The box in the pass is seen, through the square and cut open from above,
    // and the other two are not, one of them under the square and one beside it.
    let seen = [[0.0, 0.0], [5.0, 0.0], [0.0, 3.0]].map(|place| at(&picture, [1.0; 2], place));
    let ground = GROUND.map(sixteen);
    assert_eq!(seen, [over([1.0, 0.0, 0.0]), ground, over(GROUND)]);

    // There is none that nothing shows, and none without a scene to be as wide as.
    let square = |square| {
        let mut shot = shot.clone();
        shot.sections[0].square = square;
        drawn(&scene, &shot)
    };
    assert_eq!(square(None), square(Some(([1.0; 3], 0.0))));
    assert_ne!(square(None), picture);
    // One is no more than opaque, and is that where it says it is no number.
    let colour = [0.5, 0.25, 0.75];
    let opaque = square(Some((colour, 1.0)));
    for opacity in [7.0, f64::NAN] {
        assert_eq!(square(Some((colour, opacity))), opaque, "{opacity}");
    }

    // It is there, and as wide, though nothing else is.
    let hidden = |name| NodeOverride {
        visible: Some(false),
        ..NodeOverride::new(scene.nodes.place(name).expect("a node"))
    };
    shot.nodes = ["here", "unseen", "elsewhere"].map(hidden).to_vec();
    let alone = drawn(&scene, &shot);
    let far = [half - 0.1, half + 0.1].map(|far| [1.0 + far, 1.0]);
    let found = [[0.0; 2], far[0], far[1]].map(|place| at(&alone, [1.0; 2], place));
    assert_eq!(found, [over(GROUND), over(GROUND), ground]);
    shot.nodes.clear();
    let empty = drawn(&parsed(&[model("none", &[("", HERE)], "none")][1..]), &shot);
    assert!(empty
        .pixels
        .iter()
        .all(|pixel| *pixel == GROUND.map(sixteen)));
}

#[test]
fn a_section_cuts_in_every_pass() {
    // Two sheets one over the other, and a view whose first pass has both and
    // whose second has the upper one again: half opaque, it is laid on twice.
    let mut blocks = Vec::new();
    for (name, high, colour, opacity) in [
        ("low", 0.0, [1.0, 0.0, 0.0], 1.0),
        ("high", 1.0, [0.0, 1.0, 0.0], 0.5),
    ] {
        blocks.push(model(name, &[("", moved([0.0, 0.0, high]))], name));
        blocks.extend(sheet(name, 8.0, &[&[name]]).blocks());
        let mut paint = Paint::new(name, colour);
        (paint.lit, paint.opacity, paint.passes) = (false, opacity, 0b11);
        blocks.extend(paint.blocks());
    }
    let no_fog = (0, [0.0; 4], [1.0, 2.0]);
    blocks.extend(view_of("view", &[("", HERE)], &["", "high"], no_fog));
    let scene = parsed(&blocks);
    let mut shot = above([0.0, 0.0], [40, 5], RenderMode::new(RenderStyle::Solid));
    shot.view = Some(scene.views.get("view").clone());
    // Turned by the angle whose tangent is a half, the plane has gone up by one
    // where it is two farther to the left.
    let turn = 0.5f64.atan().to_degrees();
    shot.sections = vec![cut([1.0, 0.0, 0.0], [None, Some(turn - 90.0), Some(0.0)])];
    let picture = drawn(&scene, &shot);
    let [low, high] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
    let twice = under(under(low, high, 0.5), high, 0.5);
    let found = [-1.5, 0.0, 1.5].map(|x| at(&picture, [0.0; 2], [x, 0.0]));
    assert_eq!(found, [twice, low, GROUND].map(|own| own.map(sixteen)));
}

#[test]
fn sections_are_not_had_for_nothing() {
    let scene = scene(&BLOCKS, 3);
    let eye = Eye::new([4.0, -6.0, 3.0], [0.4, -0.5, 0.2]);
    let [mut shot, _] = shots(&eye);
    let taken = |shot: &Shot| {
        let mut budget = Budget::new();
        let picture = scene.draw(shot, &mut budget).expect("draws");
        (MAX_DRAWN_SAMPLES - budget.samples(), picture)
    };
    // Planes that cut nothing off, so that the picture stays as it is: each
    // costs one for each of the sixteen corners and the twenty-four faces, and
    // the box round the corners is found once.
    let (none, whole) = taken(&shot);
    let away = cut([50.0, 0.0, 0.0], [None, Some(0.0), Some(0.0)]);
    for count in [1u64, 2, 100] {
        shot.sections = vec![away; count as usize];
        let (samples, picture) = taken(&shot);
        assert_eq!(picture, whole);
        assert_eq!(samples - none, 16 + count * (16 + 24), "{count}");
        let refused = scene.draw(&shot, &mut Budget::new().drawing(samples - 1));
        assert_eq!(refused, Err(Refused::TooLong));
    }
    // Where the lines of one are to be found, each face is looked at once more.
    shot.sections = vec![away];
    let (without, _) = taken(&shot);
    shot.sections[0].lines = Some([0.0; 3]);
    assert_eq!(taken(&shot).0 - without, 24);

    // They are held till the picture is drawn, and here the eye looks past them:
    // a plane between two sides of a cube cuts the eight faces there are between
    // those, and a line has two ends, which are held as they are found, as
    // corners, and before the camera.
    let cube = self::scene(&[CUBE], 3);
    let past = Eye::new([9.0; 3], [0.0, 9.0, 9.0]);
    let mut small = Shot::new([2, 2], past.viewpoints()[0]);
    small.scale = 100.0;
    small.sections = vec![cut([0.25, 0.0, 0.0], [None, Some(0.0), Some(0.0)])];
    let least = |shot: &Shot| {
        let (mut few, mut many) = (0, MAX_DECODED_BYTES);
        while many - few > 1 {
            let bytes = (few + many) / 2;
            match cube.draw(shot, &mut Budget::of(bytes, u64::MAX)) {
                Ok(_) => many = bytes,
                Err(why) => {
                    assert_eq!(why, Refused::TooLarge);
                    few = bytes;
                }
            }
        }
        many
    };
    let without = least(&small);
    small.sections[0].lines = Some([0.0; 3]);
    let each = size_of::<[Vector; 2]>() + 2 * size_of::<Seen>() + size_of::<Mark>();
    let corners = Mesh::bare(Shape::Lines, (0..16).collect()).size();
    assert_eq!(least(&small) - without, 8 * each as u64 + corners);

    // And past as many as there are bits for, each of them still cuts.
    let last = cut([0.6, -0.4, 0.2], [None, Some(-30.0), Some(20.0)]);
    shot.sections = vec![last];
    let (_, one) = taken(&shot);
    shot.sections = [vec![away; 100], vec![last]].concat();
    assert_eq!(taken(&shot).1, one);
    assert_ne!(one, whole);
}

#[test]
fn a_spoilt_plane_cuts_without_a_fault() {
    // Numbers that no plane has, in a structure anyone may fill in.
    let scene = scene(&BLOCKS, 3);
    let eye = Eye::new([4.0, -6.0, 3.0], [0.4, -0.5, 0.2]);
    for spoilt in [f64::NAN, f64::INFINITY, f64::MAX, 0.0] {
        for which in 0..12 {
            for mut shot in shots(&eye) {
                let mut section = shown([0.5; 3], [None, Some(10.0), Some(20.0)], 0.5);
                match which {
                    0..9 => section.axes[which / 3][which % 3] = spoilt,
                    _ => section.centre[which % 3] = spoilt,
                }
                shot.sections = vec![section];
                assert_eq!(drawn(&scene, &shot).pixels.len(), 63 * 47);
            }
        }
    }
    let [mut shot, _] = shots(&eye);
    shot.sections = vec![shown([0.5; 3], [None, Some(10.0), Some(20.0)], f64::NAN)];
    shot.viewpoint = Viewpoint::new([1.0, 0.0, 0.0], [0.0; 3], [0.0, 1.0, 0.0], [0.0; 3]);
    let nothing = drawn(&scene, &shot);
    assert!(nothing
        .pixels
        .iter()
        .all(|pixel| *pixel == GROUND.map(sixteen)));
}
