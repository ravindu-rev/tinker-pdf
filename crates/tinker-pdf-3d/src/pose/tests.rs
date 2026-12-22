//! Scenes as a view has them, held to scenes that are written so.

use super::NodeOverride;
use crate::budget::Budget;
use crate::raster::tests::support::{
    cube, group, model, model_from, moved, sheet, view_of, Light, Matrix, Paint, HERE,
};
use crate::raster::tests::{above, drawn, near_to, parsed, under, Vector, EDGE, GROUND};
use crate::raster::{Picture, Section, Shot, Viewpoint};
use crate::scene::{Name, Refused, Scene};
use crate::{RenderMode, RenderStyle};

const HAND: Vector = [1.0, 0.0, 0.0];
const FINGER: Vector = [0.0, 1.0, 0.0];
const OTHER: Vector = [0.0, 0.0, 1.0];

/// A colour as a picture has it.
fn sixteen(colour: Vector) -> [u16; 3] {
    colour.map(|part| (part * 65535.0).round() as u16)
}

/// Boxes two wide, each a node with one it hangs from, where it is there, and
/// what it is painted in.
fn boxes(nodes: &[(&str, &str, Matrix, Vector, f32)]) -> Vec<Vec<u8>> {
    let mut blocks = Vec::new();
    for (name, parent, at, colour, opacity) in nodes {
        blocks.push(model(name, &[(parent, *at)], name));
        blocks.extend(cube(name, 2.0, &[&[name]]).blocks());
        let mut paint = Paint::new(name, colour.map(|part| part as f32));
        (paint.lit, paint.opacity) = (false, *opacity);
        blocks.extend(paint.blocks());
    }
    blocks
}

/// An arm that shows nothing itself, a hand that hangs from it, a finger that
/// hangs from the hand, and something else.
fn arm() -> Vec<Vec<u8>> {
    let by = |x| moved([x, 0.0, 0.0]);
    let boxes = boxes(&[
        ("hand", "arm", HERE, HAND, 1.0),
        ("finger", "hand", by(3.0), FINGER, 1.0),
        ("other", "", by(6.0), OTHER, 1.0),
    ]);
    [vec![group("arm", &[("", HERE)])], boxes].concat()
}

/// The same from above, each beside the one before it.
fn from_above() -> Shot {
    above([3.0, 0.0], [90, 30], RenderMode::new(RenderStyle::Solid))
}

/// A node of a scene's left as it is.
#[track_caller]
fn node(scene: &Scene<'_>, name: &str) -> NodeOverride {
    NodeOverride::new(scene.nodes.place(name).expect("a node"))
}

/// What of a picture is over each of the three boxes, off the diagonals of their
/// faces.
fn seen(picture: &Picture) -> [[u16; 3]; 3] {
    [0.0, 3.0, 6.0].map(|x| {
        let column = 45.0 + (x + 0.65 - 3.0) * 10.0;
        picture.pixels[15 * 90 + column as usize]
    })
}

#[test]
fn a_hidden_node_is_not_drawn() {
    let scene = parsed(&arm());
    let of = |name, visible, opacity| NodeOverride {
        visible,
        opacity,
        ..node(&scene, name)
    };
    let (no, yes) = (Some(false), Some(true));
    let half = |own| Some((own, 0.5));
    let whole = [Some((HAND, 1.0)), Some((FINGER, 1.0)), Some((OTHER, 1.0))];
    let [hand, finger, other] = whole;
    let rows = [
        (vec![], whole),
        // One that says nothing goes by the nearest above it that does.
        (vec![of("arm", no, None)], [None, None, other]),
        (vec![of("hand", no, None)], [None, None, other]),
        (vec![of("finger", no, None)], [hand, None, other]),
        (
            vec![of("arm", no, None), of("finger", yes, None)],
            [None, finger, other],
        ),
        (
            vec![
                of("finger", no, None),
                of("arm", no, None),
                of("hand", yes, None),
            ],
            [hand, None, other],
        ),
        // So does how opaque it is, which is its own and not a share of theirs.
        (
            vec![of("hand", None, Some(0.5))],
            [half(HAND), half(FINGER), other],
        ),
        (
            vec![of("arm", None, Some(0.5)), of("hand", None, Some(0.25))],
            [Some((HAND, 0.25)), Some((FINGER, 0.25)), other],
        ),
        (
            vec![of("hand", None, Some(0.5)), of("finger", None, Some(1.0))],
            [half(HAND), finger, other],
        ),
        // What is not there at all is hidden, and what is hidden is not there.
        (vec![of("arm", None, Some(0.0))], [None, None, other]),
        (vec![of("arm", None, Some(-3.0))], [None, None, other]),
        (
            vec![of("arm", None, Some(0.0)), of("finger", None, Some(0.5))],
            [None, half(FINGER), other],
        ),
        (
            vec![of("arm", None, Some(0.0)), of("finger", yes, None)],
            [None, None, other],
        ),
        (
            vec![of("arm", no, None), of("hand", None, Some(1.0))],
            [None, None, other],
        ),
        (vec![of("hand", None, Some(7.0))], whole),
        (vec![of("hand", None, Some(f64::NAN))], whole),
        // The last there is for a node is all there is.
        (
            vec![of("hand", no, Some(0.25)), of("hand", None, Some(0.5))],
            [half(HAND), half(FINGER), other],
        ),
        (vec![of("arm", no, None), of("arm", None, None)], whole),
        // And one that the scene does not have is of nothing.
        (
            vec![NodeOverride {
                visible: no,
                ..NodeOverride::new(4)
            }],
            whole,
        ),
    ];
    for (nodes, wanted) in rows {
        let mut shot = from_above();
        shot.nodes = nodes;
        let picture = drawn(&scene, &shot);
        // Seen through, a box has two of its sides one over the other.
        let wanted = wanted.map(|own| match own {
            Some((colour, 1.0)) => colour,
            Some((colour, opacity)) => under(under(GROUND, colour, opacity), colour, opacity),
            None => GROUND,
        });
        for (seen, wanted) in seen(&picture).iter().zip(wanted) {
            near_to(seen, wanted, 0.00002);
        }
    }
}

#[test]
fn a_node_lets_through_what_its_glass_does_too() {
    // One as opaque as a half, whichever of the two says so, and a quarter where
    // both do. So is what one colour is drawn in, and are lines. There is a wall
    // behind it, which is as it is whatever the pane is drawn in.
    let of = |opacity| {
        let mut blocks = vec![
            model("pane", &[("", HERE)], "pane"),
            model("wall", &[("", moved([0.0, 0.0, -1.0]))], "wall"),
        ];
        for (name, colour, opacity) in [("pane", HAND, opacity), ("wall", OTHER, 1.0)] {
            blocks.extend(sheet(name, 40.0, &[&[name]]).blocks());
            let mut paint = Paint::new(name, colour.map(|part| part as f32));
            (paint.lit, paint.opacity) = (false, opacity);
            blocks.extend(paint.blocks());
        }
        parsed(&blocks)
    };
    let [clear, glass] = [1.0, 0.5].map(of);
    let mut shot = above([0.0, 0.0], [9, 9], RenderMode::new(RenderStyle::Solid));
    shot.mode.face_colour = Some(FINGER);
    shot.mode.opacity = 0.5;
    let mut look = |scene: &Scene<'_>, style, opacity| {
        shot.mode.style = style;
        let pane = NodeOverride {
            opacity,
            ..node(scene, "pane")
        };
        let wall = NodeOverride {
            mode: Some(RenderMode::new(RenderStyle::Solid)),
            ..node(scene, "wall")
        };
        shot.nodes = vec![pane, wall];
        drawn(scene, &shot).pixels[40]
    };
    let red = |opacity| under(OTHER, HAND, opacity);
    let (solid, box_) = (RenderStyle::Solid, RenderStyle::TransparentBoundingBox);
    let through = RenderStyle::Transparent;
    let one = |opacity| under(OTHER, FINGER, opacity);
    for (scene, style, opacity, wanted) in [
        (&clear, solid, None, HAND),
        (&clear, solid, Some(0.5), red(0.5)),
        (&glass, solid, None, red(0.5)),
        (&glass, solid, Some(1.0), red(0.5)),
        (&glass, solid, Some(0.5), red(0.25)),
        (&glass, through, Some(0.5), red(0.125)),
        (&clear, box_, None, one(0.5)),
        (&clear, box_, Some(0.5), one(0.25)),
        (&clear, RenderStyle::Illustration, Some(0.5), one(0.5)),
    ] {
        let found = look(scene, style, opacity);
        near_to(&found, wanted, 0.00002);
    }

    // The edge of a box, with nothing but the ground behind it.
    let scene = parsed(&arm());
    let mut shot = above([0.0, 1.0], [9, 9], RenderMode::new(RenderStyle::Wireframe));
    shot.mode.edge_colour = EDGE;
    shot.nodes = vec![NodeOverride {
        opacity: Some(0.25),
        ..node(&scene, "arm")
    }];
    let edge = drawn(&scene, &shot).pixels[40];
    near_to(&edge, under(GROUND, EDGE, 0.25), 0.00002);
}

#[test]
fn a_view_may_show_what_the_file_does_not() {
    // One face that is seen from above, of a model with these sides drawn.
    for (sides, both) in [(0, true), (1, false), (2, false), (3, true)] {
        let mut blocks = vec![group("arm", &[("", HERE)])];
        blocks.push(model_from("pane", &[("arm", HERE)], "pane", sides));
        blocks.extend(sheet("pane", 40.0, &[&["pane"]]).blocks());
        let mut paint = Paint::new("pane", [1.0, 0.0, 0.0]);
        paint.lit = false;
        blocks.extend(paint.blocks());
        let scene = parsed(&blocks);
        let own = [sides & 1 == 1, sides & 2 == 2];
        for (name, visible, wanted) in [
            ("pane", None, own),
            ("pane", Some(true), if both { [true; 2] } else { own }),
            ("arm", Some(true), if both { [true; 2] } else { own }),
            ("pane", Some(false), [false; 2]),
        ] {
            let mut shot = above([0.0, 0.0], [3, 3], RenderMode::new(RenderStyle::Solid));
            shot.nodes = vec![NodeOverride {
                visible,
                ..node(&scene, name)
            }];
            let up = [0.0, 0.0, 1.0];
            let [x, y] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
            let below = Viewpoint::new(x, y, up, [0.0, 0.0, -50.0]);
            let found = [shot.viewpoint, below].map(|viewpoint| {
                shot.viewpoint = viewpoint;
                drawn(&scene, &shot).pixels[4]
            });
            let wanted = wanted.map(|seen| if seen { HAND } else { GROUND });
            assert_eq!(found, wanted.map(sixteen), "{sides}, {name}");
        }
    }
}

/// A wall that a lamp lights, which hangs from an arm with a hand between them,
/// and a box in the hand.
fn lamp(arm: Matrix, hand: Matrix, shines: bool) -> Vec<Vec<u8>> {
    let mut blocks = vec![
        group("arm", &[("", arm)]),
        model("hand", &[("arm", hand)], "box"),
        model("wall", &[("", moved([0.0, 0.0, -3.0]))], "wall"),
    ];
    blocks.extend(cube("box", 1.0, &[&["paint"]]).blocks());
    blocks.extend(sheet("wall", 40.0, &[&["paint"]]).blocks());
    blocks.extend(Paint::new("paint", [0.75, 0.5, 0.25]).blocks());
    let mut light = Light::new("lamp", 2, HERE);
    light.parents = vec![("hand", moved([1.5, 0.0, 0.0]))];
    (light.colour, light.weakens) = ([1.0; 3], [0.5, 0.25, 0.0]);
    let lights = if shines {
        light.blocks().to_vec()
    } else {
        Vec::new()
    };
    [blocks, lights].concat()
}

#[test]
fn a_view_lays_a_node_with_all_that_hangs_from_it() {
    // By a quarter of a turn, twice as large and somewhere else: a scene in which
    // a view lays a node so is one whose file does.
    let turned: Matrix = [
        0.0, 2.0, 0.0, 0.0, -2.0, 0.0, 0.0, 0.0, 0.0, 0.0, 2.0, 0.0, 1.0, -1.5, 0.5, 1.0,
    ];
    let by = moved([-2.0, 0.5, 0.25]);
    let scene = parsed(&lamp(HERE, by, true));
    let mut shot = above([0.0, 0.0], [80, 60], RenderMode::new(RenderStyle::Solid));
    let plain = drawn(&scene, &shot);
    for (name, written) in [
        ("arm", lamp(turned, by, true)),
        ("hand", lamp(HERE, turned, true)),
    ] {
        shot.nodes = vec![NodeOverride {
            matrix: Some(turned.map(f64::from)),
            ..node(&scene, name)
        }];
        let picture = drawn(&scene, &shot);
        assert_ne!(picture, plain);
        shot.nodes.clear();
        assert_eq!(picture, drawn(&parsed(&written), &shot), "{name}");
    }

    // A lamp that is not there lights nothing, whatever of it is hidden.
    let dark = drawn(&parsed(&lamp(HERE, by, false)), &shot);
    assert_ne!(dark, plain);
    for (visible, opacity) in [(Some(false), None), (None, Some(0.0))] {
        let hidden = |name| NodeOverride {
            visible,
            opacity,
            ..node(&scene, name)
        };
        shot.nodes = vec![hidden("lamp")];
        assert_eq!(drawn(&scene, &shot), dark);
        // With the lamp goes the hand it hangs from.
        shot.nodes = vec![hidden("arm")];
        let without = drawn(&scene, &shot);
        shot.nodes.push(NodeOverride {
            visible: Some(true),
            opacity: Some(1.0),
            ..node(&scene, "lamp")
        });
        assert_ne!(drawn(&scene, &shot), without);
    }

    // One that hangs from two is laid so in each of them.
    let twice = [("arm", HERE), ("other", HERE)];
    let mut blocks = vec![
        group("arm", &[("", moved([1.0, 0.0, 0.0]))]),
        group("other", &[("", moved([0.0, 2.0, 0.0]))]),
        group("finger", &twice),
    ];
    blocks.push(group("nail", &[("finger", moved([0.0, 0.0, 4.0]))]));
    let scene = parsed(&blocks);
    let nodes = [NodeOverride {
        matrix: Some(moved([0.0, 0.0, 8.0]).map(f64::from)),
        ..node(&scene, "finger")
    }];
    let at = |nodes: &[NodeOverride]| -> Vec<(Name, Vector)> {
        let places = scene.posed(nodes).places;
        let places = places.iter().filter_map(|place| {
            let (name, _) = scene.nodes.at(place.node)?;
            let [.., x, y, z, _] = place.to_world;
            Some((name.clone(), [x, y, z]))
        });
        let mut places: Vec<_> = places.collect();
        places.sort_by(|one, other| one.partial_cmp(other).expect("numbers"));
        places
    };
    let wanted = |high: f64| {
        [
            ("arm", [1.0, 0.0, 0.0]),
            ("finger", [0.0, 2.0, high]),
            ("finger", [1.0, 0.0, high]),
            ("nail", [0.0, 2.0, high + 4.0]),
            ("nail", [1.0, 0.0, high + 4.0]),
            ("other", [0.0, 2.0, 0.0]),
        ]
        .map(|(name, at)| (Name::from(name), at))
    };
    assert_eq!(at(&[]), wanted(0.0));
    assert_eq!(at(&nodes), wanted(8.0));
}

#[test]
fn a_node_has_a_mode_of_its_own() {
    let scene = parsed(&arm());
    let mut mode = RenderMode::new(RenderStyle::Illustration);
    mode.face_colour = Some([1.0, 1.0, 0.0]);
    mode.edge_colour = EDGE;
    let mut shot = from_above();
    shot.nodes = vec![NodeOverride {
        mode: Some(mode),
        ..node(&scene, "hand")
    }];
    // The finger is not of the hand's mode, though it hangs from that.
    let picture = drawn(&scene, &shot);
    let wanted = [[1.0, 1.0, 0.0], FINGER, OTHER];
    assert_eq!(seen(&picture), wanted.map(sixteen));
    // Nor are its edges, a pixel within the left side of each.
    let edge = |picture: &Picture, x: f64| {
        let column = 45.0 + (x - 0.95 - 3.0) * 10.0;
        picture.pixels[15 * 90 + column as usize]
    };
    let found = [0.0, 3.0, 6.0].map(|x| edge(&picture, x));
    assert_eq!(found, [EDGE, FINGER, OTHER].map(sixteen));

    // From which fold on an edge is one is its own too: seen from above and
    // aside, a box has one of a right angle between two sides that both show.
    let aside = Viewpoint::new(
        [1.0, 0.0, 0.0],
        [0.0, 0.8, -0.6],
        [0.0, -0.6, -0.8],
        [3.0, 30.0, 40.0],
    );
    let mut folds = |own: f64, all: f64| {
        shot.viewpoint = aside;
        shot.mode = mode;
        shot.mode.crease = all;
        (mode.crease, mode.style) = (own, RenderStyle::Illustration);
        shot.nodes[0].mode = Some(mode);
        // Where the edge of the first and of the last is, up and near.
        let picture = drawn(&scene, &shot);
        [0.0, 6.0].map(|x: f64| {
            let row = 15.0 - (0.8 - 0.6) * 10.0;
            let column = 45.0 + (x + 0.55 - 3.0) * 10.0;
            picture.pixels[row as usize * 90 + column as usize] == sixteen(EDGE)
        })
    };
    assert_eq!(folds(80.0, 80.0), [true, true]);
    assert_eq!(folds(100.0, 80.0), [false, true]);
    assert_eq!(folds(80.0, 100.0), [true, false]);
}

#[test]
fn what_is_hidden_is_not_missed() {
    // A finger whose mesh ends before it begins.
    let mut blocks = arm();
    let at = |blocks: &[Vec<u8>]| blocks.len();
    let whole = at(&blocks);
    blocks.retain(|block| {
        // The base of its mesh, by the block's kind and the name in it.
        let base = block[..4] == 0xFFFF_FF3Bu32.to_le_bytes();
        !(base && block.windows(6).any(|name| name == b"finger"))
    });
    assert_eq!(at(&blocks), whole - 1);
    let file = crate::raster::tests::support::file(&blocks);
    let scene = Scene::parse(&file).expect("a file");
    let lost = |shot: &Shot| scene.draw(shot, &mut Budget::new()).expect("draws").lost;
    let mut shot = from_above();
    let finger = (Name::from("finger"), Refused::CutOff);
    assert_eq!(lost(&shot), [finger]);
    let hidden = NodeOverride {
        visible: Some(false),
        ..node(&scene, "hand")
    };
    shot.nodes = vec![hidden];
    assert_eq!(lost(&shot), []);
    let mut section = Section::new([0.0; 3], [None, Some(0.0), Some(0.0)]).expect("a plane");
    section.square = Some(([1.0; 3], 0.5));
    shot.sections = vec![section];
    assert_eq!(lost(&shot), []);
    shot.sections.clear();

    // Nor is it decoded, but where a square is as wide as all there is.
    let scene = parsed(&arm());
    shot.nodes = ["arm", "other"].map(|name| node(&scene, name)).to_vec();
    let decoded = |shot: &Shot| {
        // Room for the picture and for nothing else.
        let mut room = Budget::of(90 * 30 * 6, u64::MAX);
        match scene.draw(shot, &mut room) {
            Err(why) => why == Refused::TooLarge,
            Ok(_) => false,
        }
    };
    assert!(decoded(&shot));
    for own in &mut shot.nodes {
        own.visible = Some(false);
    }
    assert!(!decoded(&shot));
    let mut bare = section;
    bare.square = None;
    shot.sections = vec![bare];
    assert!(!decoded(&shot));
    shot.sections = vec![section];
    assert!(decoded(&shot));
}

#[test]
fn a_view_shows_no_more_of_a_node_than_its_passes_do() {
    let mut blocks = arm();
    let no_fog = (0, [0.0; 4], [1.0, 2.0]);
    blocks.extend(view_of("view", &[("", HERE)], &["hand"], no_fog));
    let scene = parsed(&blocks);
    let mut shot = from_above();
    shot.view = Some(scene.views.get("view").clone());
    let of = |name, visible| NodeOverride {
        visible: Some(visible),
        ..node(&scene, name)
    };
    for (nodes, wanted) in [
        (vec![], [HAND, FINGER, GROUND]),
        (vec![of("other", true)], [HAND, FINGER, GROUND]),
        (vec![of("finger", false)], [HAND, GROUND, GROUND]),
        (vec![of("arm", false)], [GROUND; 3]),
    ] {
        shot.nodes = nodes;
        let found = seen(&drawn(&scene, &shot));
        assert_eq!(found, wanted.map(sixteen));
    }
}
