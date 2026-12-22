//! A Universal 3D file (`docs/design/3d.md`), as a 3D annotation's stream
//! carries it, read into a scene, with every place of its nodes, every image it
//! holds and everything it keeps compressed asked for.
//!
//! The file is untrusted input, and its reader's one error is for bytes that do
//! not begin with a file header, so all that is wrong past it comes out as a
//! warning. What is asserted beyond "it did not panic":
//!
//! - **a scene is what it says it is**: everything it declares is found by its
//!   name, every place in the world is of a node it has and comes after the one
//!   it hangs from, a list that was cut is as long as a list may be, and the
//!   bytes of an image are no more than the file's;
//! - **what is decoded is what was stated**: a motion has the tracks and a set
//!   of weights the positions its declaration says, or it is refused by name.
//!
//! # What this target cannot find, and what covers it instead
//!
//! Every assertion is about **shape**. None asks whether a number is the one the
//! file's writer meant, so a decoder that reads every compressed number one too
//! high passes here exactly as a right one does. The unit tests of
//! `tinker-pdf-3d` hold the numbers to the encoder ECMA-363 publishes beside its
//! decoder, and each declaration to its table.
//!
//! What is decoded is under a budget lower than the engine's own, since one
//! input may declare any number of things that each spend a whole one, and a
//! session gives an input twenty seconds.
//!
//! The input is the file, whole: there is no control prefix.
//! `crates/tinker-pdf-3d/tests/u3d_seeds.rs` replays every committed seed.
#![no_main]
use libfuzzer_sys::fuzz_target;

use tinker_pdf_3d::{Budget, ImageSource, Modifier, Scene, MAX_INSTANCES};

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

    for (_, texture) in scene.textures.iter() {
        for image in &texture.images {
            if let ImageSource::Held(held) = &image.source {
                assert!(scene.image(held).len() <= data.len());
            }
        }
    }

    let mut budget = Budget::of(1 << 26, 1 << 26);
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
});
