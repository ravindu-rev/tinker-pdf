//! The committed seeds of `fuzz/fuzz_targets/u3d.rs`, replayed on stable.
//!
//! The target needs nightly, so nothing would read `fuzz/corpus/u3d/` unless
//! somebody ran `cargo fuzz`, and a seed the reader stops at its first block
//! reads as coverage it is not. A seed's name says what it is for by the word it
//! begins with:
//!
//! | Word | What the seed is |
//! | --- | --- |
//! | `refused` | no file of 3D artwork |
//! | `warned` | a scene something of which was passed over or stands in for another |
//! | `crowded` | a scene with more places in the world than are listed |
//! | `spoilt` | a scene a motion or a shape of which cannot be decoded |
//! | `short` | a scene a shape of which ends before the file says it does |
//! | `seen` | a whole scene, something of which is in a picture taken of it, with all its textures |
//! | any other | a whole scene, all of it decoded |
//!
//! Three pictures are drawn of every scene in every render mode, in the light of
//! one scheme after another, and have all its models but those: one of all there
//! is, one of what the scene's first view is shown, and one of a scene cut open
//! in which something is made of each of its first nodes. One of the three, each
//! in its turn, is drawn window by window too and is the same.

use std::path::Path;

use tinker_pdf_3d::{
    Budget, Image, ImageFormat, LightingScheme, Modifier, NodeOverride, Refused, RenderMode,
    RenderStyle, Scene, Section, Shot, TextureChannels, Viewpoint,
};

const STYLES: [RenderStyle; 15] = [
    RenderStyle::Solid,
    RenderStyle::SolidWireframe,
    RenderStyle::Transparent,
    RenderStyle::TransparentWireframe,
    RenderStyle::BoundingBox,
    RenderStyle::TransparentBoundingBox,
    RenderStyle::TransparentBoundingBoxOutline,
    RenderStyle::Wireframe,
    RenderStyle::ShadedWireframe,
    RenderStyle::HiddenWireframe,
    RenderStyle::Vertices,
    RenderStyle::ShadedVertices,
    RenderStyle::Illustration,
    RenderStyle::SolidOutline,
    RenderStyle::ShadedIllustration,
];

const SCHEMES: [LightingScheme; 4] = [
    LightingScheme::Artwork,
    LightingScheme::Hard,
    LightingScheme::Cube,
    LightingScheme::Headlamp,
];

/// An image as the seeds have theirs: how wide and how high it is, how many
/// numbers a pixel has, and all of them from the top.
fn plain(_: ImageFormat, bytes: &[u8], _: &mut Budget) -> Result<Image, Refused> {
    let [width, height, 4, samples @ ..] = bytes else {
        return Err(Refused::Broken);
    };
    Ok(Image {
        width: (*width).into(),
        height: (*height).into(),
        channels: TextureChannels::Rgba,
        samples: samples.to_vec(),
    })
}

#[test]
fn every_seed_does_what_its_name_says() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/corpus/u3d");
    let mut seeds = 0;
    for entry in std::fs::read_dir(&dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display())) {
        let path = entry.expect("a directory entry").path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{name}: {e}"));
        let of = |word: &str| name.split('-').next() == Some(word);
        seeds += 1;
        let scene = match Scene::parse(bytes) {
            Ok(scene) => scene.with_decoder(plain),
            Err(error) => {
                assert!(of("refused"), "{name}: {error}");
                continue;
            }
        };
        assert!(!of("refused"), "{name} is read");
        assert_eq!(of("warned"), !scene.warnings.is_empty(), "{name}");
        assert_eq!(of("crowded"), scene.instances().cut, "{name}");

        let mut budget = Budget::new();
        let mut decoded = true;
        let mut short = false;
        for (_, model) in scene.models.iter() {
            match scene.mesh(model, u32::MAX, &mut budget) {
                Ok(mesh) => short |= mesh.stopped.is_some(),
                Err(_) => decoded = false,
            }
        }
        assert_eq!(of("short"), short, "{name}");
        for (_, motion) in scene.motions.iter() {
            match scene.tracks(motion, &mut budget) {
                Ok(tracks) => assert_eq!(tracks.len(), motion.tracks as usize, "{name}"),
                Err(_) => decoded = false,
            }
        }
        for modifier in scene.models.iter().flat_map(|(_, model)| &model.modifiers) {
            let Modifier::BoneWeights(weights) = modifier else {
                continue;
            };
            match scene.weights(weights, &mut budget) {
                Ok(all) => assert_eq!(all.positions(), weights.positions as usize, "{name}"),
                Err(_) => decoded = false,
            }
        }
        assert_eq!(of("spoilt"), !decoded, "{name}");

        let [side, up, forward] = [[1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0]];
        let mut shot = Shot::new(
            [24, 16],
            Viewpoint::new(side, up, forward, [0.25, -4.0, 0.5]),
        );
        let first = scene.views.iter().next().map(|(_, view)| view);
        let turns = [None, Some(-30.0), Some(20.0)];
        let mut section = Section::new([0.25, 0.0, 0.5], turns).expect("a plane");
        section.square = Some(([0.0, 0.5, 1.0], 0.5));
        section.lines = Some([0.0, 1.0, 0.0]);
        let mut nodes = [0, 1, 2, scene.nodes.len()].map(NodeOverride::new);
        (nodes[0].visible, nodes[0].opacity) = (Some(true), Some(0.5));
        nodes[1].mode = Some(RenderMode::new(RenderStyle::SolidWireframe));
        nodes[2].visible = Some(false);
        nodes[3].matrix = Some([f64::NAN; 16]);
        for (at, style) in STYLES.into_iter().enumerate() {
            shot.mode = RenderMode::new(style);
            // In a colour there is nothing else of.
            shot.mode.face_colour = Some([0.5; 3]);
            shot.lighting = SCHEMES[at % SCHEMES.len()];
            let three = [(None, false), (first, false), (None, true)];
            for (which, (view, changed)) in three.into_iter().enumerate() {
                shot.view = view.cloned();
                (shot.sections, shot.nodes) = if changed {
                    (vec![section], nodes.to_vec())
                } else {
                    (Vec::new(), Vec::new())
                };
                let picture = scene.draw(&shot, &mut Budget::new());
                let picture = picture.unwrap_or_else(|why| panic!("{name}, {style:?}: {why}"));
                assert_eq!(picture.cut, of("crowded"), "{name}");
                assert!(
                    picture.lost.is_empty() || of("spoilt") || of("short"),
                    "{name}"
                );
                let shows = picture.pixels.iter().any(|pixel| *pixel != [u16::MAX; 3]);
                let whole = shows && picture.bare.is_empty();
                assert!(whole || !of("seen"), "{name}, {style:?}");

                if which != at % 3 {
                    continue;
                }
                let staged = scene.stage(&shot, &mut Budget::new()).expect("stages");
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
                assert_eq!(crowded, picture.crowded, "{name}, {style:?}");
            }
        }
    }
    assert!(seeds > 15, "{seeds} seeds");
}
