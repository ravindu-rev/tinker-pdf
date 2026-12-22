//! A Universal 3D file (`docs/design/3d.md`), as a 3D annotation's stream
//! carries it, read into a scene, with every place of its nodes, every image it
//! holds and everything it keeps compressed asked for, and pictures drawn of it.
//!
//! The file is untrusted input, and its reader's one error is for bytes that do
//! not begin with a file header, so all that is wrong past it comes out as a
//! warning. What is asserted beyond "it did not panic":
//!
//! - **a scene is what it says it is**: everything it declares is found by its
//!   name, every place in the world is of a node it has and comes after the one
//!   it hangs from, whether or not a view lays the nodes otherwise, a list that
//!   was cut is as long as a list may be, and the bytes of an image are no more
//!   than the file's;
//! - **what is decoded is what was stated**: a motion has the tracks and a set
//!   of weights the positions its declaration says, or it is refused by name;
//! - **a mesh can be drawn as it is**: every corner names a position, a normal,
//!   colours and coordinates its lists have, and those its part says it names;
//!   and at a lower resolution it has no more positions than at the highest;
//! - **a picture is all there or refused**: it has the pixels it was asked for,
//!   what it lacks is a node or a texture of the scene, and nothing but its
//!   budget keeps it from being drawn, whatever lights it, whichever view of the
//!   scene's it is shown in, whatever is made of its nodes, with planes that cut
//!   it open and without, and whether or not its images can be decoded;
//! - **a picture is one whatever windows it is drawn in**: put together from some
//!   it has the same pixels, and lacks the same.
//!
//! # What this target cannot find, and what covers it instead
//!
//! Every assertion is about **shape**. None asks whether a number is the one the
//! file's writer meant, so a decoder that reads every compressed number one too
//! high passes here exactly as a right one does. The unit tests of
//! `tinker-pdf-3d` hold the numbers to the encoder ECMA-363 publishes beside its
//! decoder, each declaration to its table, and each mesh to one that a second
//! writer keeps as plain lists, and pictures to the formulas of the standards.
//!
//! What is decoded is under one budget and each picture under another, lower
//! than the engine's own, since one input may declare any number of things that
//! would each spend a whole one, and a session gives an input twenty seconds.
//!
//! The input is the file, whole: there is no control prefix.
//! `crates/tinker-pdf-3d/tests/u3d_seeds.rs` replays every committed seed.
#![no_main]
use libfuzzer_sys::fuzz_target;

use tinker_pdf_3d::{
    Budget, Content, Geometry, Image, ImageFormat, ImageSource, Instances, LightingScheme, Mesh,
    Modifier, NodeOverride, Picture, Refused, RenderMode, RenderStyle, Scene, Section, Shot,
    TextureChannels, View, Viewpoint, MAX_INSTANCES,
};

/// Holds every corner of a mesh to its lists and to its part.
fn drawable(mesh: &Mesh, geometry: &Geometry) {
    let within = |at: Option<u32>, count: usize| at.is_none_or(|at| (at as usize) < count);
    for element in 0..mesh.len() {
        let part = &geometry.parts[mesh.part(element).unwrap() as usize];
        for corner in 0..mesh.corners() {
            let corner = mesh.corner(element, corner).unwrap();
            assert!(within(Some(corner.position), mesh.positions.len()));
            assert!(within(corner.normal, mesh.normals.len()));
            assert!(within(corner.diffuse, mesh.diffuse.len()));
            assert!(within(corner.specular, mesh.specular.len()));
            for at in corner.texture {
                assert!(within(Some(*at), mesh.texture.len()));
            }
            let named = (corner.diffuse.is_some(), corner.specular.is_some());
            assert_eq!(named, (part.diffuse, part.specular));
            assert_eq!(corner.texture.len(), part.layers.len());
        }
    }
}

/// An image as the seeds have theirs: how wide and how high it is, how many
/// numbers a pixel has, and all of them from the top. Whether it has as many as
/// that asks for is the scene's to see.
fn plain(_: ImageFormat, bytes: &[u8], _: &mut Budget) -> Result<Image, Refused> {
    let [width, height, each, samples @ ..] = bytes else {
        return Err(Refused::CutOff);
    };
    let channels = match each {
        1 => TextureChannels::Grey,
        2 => TextureChannels::GreyAlpha,
        3 => TextureChannels::Rgb,
        4 => TextureChannels::Rgba,
        _ => TextureChannels::Alpha,
    };
    Ok(Image {
        width: (*width).into(),
        height: (*height).into(),
        channels,
        samples: samples.to_vec(),
    })
}

/// Two planes that go through what is round the origin of the world, one of them
/// with all that shows it.
fn sections() -> Vec<Section> {
    let turns = [None, Some(-30.0), Some(20.0)];
    let mut shown = Section::new([0.25, 0.0, 0.5], turns).unwrap();
    shown.square = Some(([0.0, 0.5, 1.0], 0.5));
    shown.lines = Some([0.0, 1.0, 0.0]);
    let turns = [Some(15.0), Some(0.0), None];
    vec![shown, Section::new([0.0, 0.5, 0.75], turns).unwrap()]
}

/// Something made of each of the scene's first nodes, and of one it does not
/// have.
fn nodes(scene: &Scene<'_>) -> Vec<NodeOverride> {
    let mut nodes = [0, 1, 2, 3, scene.nodes.len()].map(NodeOverride::new);
    (nodes[0].visible, nodes[0].opacity) = (Some(true), Some(0.5));
    let mut turned = [0.0; 16];
    for (at, part) in [(1, 0.5), (4, -2.0), (10, 1.0), (12, 0.25), (15, 1.0)] {
        turned[at] = part;
    }
    nodes[1].matrix = Some(turned);
    nodes[2].mode = Some(RenderMode::new(RenderStyle::SolidWireframe));
    nodes[3].visible = Some(false);
    nodes[4].matrix = Some([f64::NAN; 16]);
    nodes.to_vec()
}

/// What one picture may take.
fn of_one() -> Budget {
    Budget::of(1 << 24, 1 << 22).drawing(1 << 22)
}

/// Holds a picture to what it is drawn window by window.
fn in_windows(scene: &Scene<'_>, shot: &Shot, picture: &Picture) {
    let staged = scene.stage(shot, &mut of_one()).unwrap();
    assert_eq!((&staged.lost, &staged.bare), (&picture.lost, &picture.bare));
    let mut crowded = false;
    for (down, rows) in picture.pixels.chunks(5 * 24).enumerate() {
        for across in 0..3 {
            let from = [across * 9, down as u32 * 5];
            let mut window = [[7; 3]; 9 * 5];
            crowded |= staged.draw(from, [9, 5], &mut window);
            for (own, row) in window.chunks(9).zip(rows.chunks(24)) {
                let row = &row[from[0] as usize..];
                assert!(own.iter().zip(row).all(|(own, pixel)| own == pixel));
            }
        }
    }
    assert_eq!(crowded, picture.crowded);
}

/// Draws the scene from a place in some modes and lights, by turns in perspective
/// as it is, and without cut open and with its nodes changed.
fn draws(
    scene: &Scene<'_>,
    viewpoint: Viewpoint,
    view: Option<View>,
    modes: [(RenderStyle, LightingScheme); 4],
) {
    let mut shot = Shot::new([24, 16], viewpoint);
    shot.view = view;
    for (style, lighting) in modes {
        shot.perspective = !shot.perspective;
        (shot.sections, shot.nodes) = if shot.perspective {
            (Vec::new(), Vec::new())
        } else {
            (sections(), nodes(scene))
        };
        shot.mode = RenderMode::new(style);
        shot.lighting = lighting;
        match scene.draw(&shot, &mut of_one()) {
            Ok(picture) => {
                assert_eq!(picture.size, shot.size);
                assert_eq!(picture.pixels.len(), 24 * 16);
                for (node, _) in &picture.lost {
                    assert!(scene.nodes.find(node).is_some());
                }
                for (texture, why) in &picture.bare {
                    assert!(scene.textures.find(texture).is_some());
                    assert!(!matches!(why, Refused::TooLarge | Refused::TooLong));
                }
                in_windows(scene, &shot, &picture);
            }
            Err(why) => assert!(matches!(why, Refused::TooLarge | Refused::TooLong)),
        }
    }
}

fuzz_target!(|data: &[u8]| {
    let Ok(scene) = Scene::parse(data) else {
        return;
    };
    for warning in &scene.warnings {
        assert!(!warning.to_string().is_empty());
    }
    for (at, (name, node)) in scene.nodes.iter().enumerate() {
        assert_eq!(scene.nodes.place(name), Some(at));
        assert_eq!(scene.nodes.find(name), Some(node));
        assert!(!name.is_empty() && node.parents.len() <= data.len());
    }

    let instances = scene.instances();
    for (at, place) in instances.places.iter().enumerate() {
        assert!(place.node < scene.nodes.len());
        assert!(place.parent.is_none_or(|above| above < at));
    }
    assert!(instances.places.len() <= MAX_INSTANCES);
    let posed = scene.posed(&nodes(&scene));
    assert_eq!(posed.cut, instances.cut);
    let ways = |of: &Instances| -> Vec<_> {
        let places = of.places.iter();
        places.map(|place| (place.node, place.parent)).collect()
    };
    assert_eq!(ways(&posed), ways(&instances));

    for (_, texture) in scene.textures.iter() {
        for image in &texture.images {
            if let ImageSource::Held(held) = &image.source {
                assert!(scene.image(held).len() <= data.len());
            }
        }
    }

    let mut budget = Budget::of(1 << 26, 1 << 24);
    for (_, model) in scene.models.iter() {
        let Ok(mesh) = scene.mesh(model, u32::MAX, &mut budget) else {
            continue;
        };
        drawable(&mesh, &model.geometry);
        let half = mesh.positions.len() / 2;
        if let Ok(less) = scene.mesh(model, half as u32, &mut budget) {
            drawable(&less, &model.geometry);
            assert!(less.positions.len() <= mesh.positions.len());
        }
    }
    for (_, motion) in scene.motions.iter() {
        if let Ok(tracks) = scene.tracks(motion, &mut budget) {
            assert_eq!(tracks.len(), motion.tracks as usize);
        }
    }
    for modifier in scene.models.iter().flat_map(|(_, model)| &model.modifiers) {
        if let Modifier::BoneWeights(weights) = modifier {
            if let Ok(all) = scene.weights(weights, &mut budget) {
                assert_eq!(all.positions(), weights.positions as usize);
                assert!(all.of(all.positions()).is_empty());
            }
        }
    }

    // From beside the origin of its world without its images, and with them from
    // there and from the first of its own views, of what that is shown.
    let own = instances.places.iter().find_map(|place| {
        let (_, node) = scene.nodes.at(place.node)?;
        match &node.content {
            Content::View { resource, .. } => Some((place.to_world, resource)),
            _ => None,
        }
    });
    let own = own.map(|(to_world, view)| (Viewpoint::of_node(&to_world), scene.views.get(view)));
    let own = own.map(|(viewpoint, view)| (viewpoint, view.clone()));
    let beside = [0.25, -4.0, 0.5];
    let [side, up, forward] = [[1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0]];
    let beside = Viewpoint::new(side, up, forward, beside);
    let modes = [
        (RenderStyle::Transparent, LightingScheme::Artwork),
        (RenderStyle::TransparentWireframe, LightingScheme::Cad),
        (RenderStyle::SolidOutline, LightingScheme::Unlit),
        (RenderStyle::ShadedWireframe, LightingScheme::Cube),
    ];
    draws(&scene, beside, None, modes);
    let scene = scene.with_decoder(plain);
    let modes = [
        (RenderStyle::ShadedIllustration, LightingScheme::Artwork),
        (RenderStyle::Solid, LightingScheme::Headlamp),
        (RenderStyle::ShadedVertices, LightingScheme::Artwork),
        (
            RenderStyle::TransparentBoundingBoxOutline,
            LightingScheme::Artwork,
        ),
    ];
    draws(&scene, beside, None, modes);
    if let Some((viewpoint, view)) = own {
        let modes = [
            (RenderStyle::Solid, LightingScheme::Artwork),
            (RenderStyle::SolidWireframe, LightingScheme::Hard),
            (RenderStyle::Illustration, LightingScheme::Artwork),
            (RenderStyle::Transparent, LightingScheme::Night),
        ];
        draws(&scene, viewpoint, Some(view), modes);
    }
});
