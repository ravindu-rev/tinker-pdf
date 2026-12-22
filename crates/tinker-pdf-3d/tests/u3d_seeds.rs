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
//! | any other | a whole scene, all of it decoded |

use std::path::Path;

use tinker_pdf_3d::{Budget, Modifier, Scene};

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
            Ok(scene) => scene,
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
    }
    assert!(seeds > 15, "{seeds} seeds");
}
