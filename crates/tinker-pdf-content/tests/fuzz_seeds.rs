//! The `content_objects` fuzz target's committed seeds, replayed on stable
//! through the run the target makes (`fuzz/src/objects.rs`): a target nobody
//! can build without a nightly toolchain is not the only thing that holds what
//! it asserts.

use tinker_pdf_content::objects::{ObjectDevice, ObjectKind, StreamObjects};

#[path = "../../../fuzz/src/objects.rs"]
mod objects;

fn seeds() -> Vec<(String, Vec<u8>)> {
    let directory = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../fuzz/corpus/content_objects"
    );
    let mut seeds: Vec<(String, Vec<u8>)> = std::fs::read_dir(directory)
        .expect("the committed corpus")
        .map(|entry| entry.expect("an entry").path())
        .map(|path| {
            let bytes = std::fs::read(&path).expect("a seed");
            (path.display().to_string(), bytes)
        })
        .collect();
    seeds.sort();
    seeds
}

/// Every seed holds to what the target asserts, and so does every beginning of
/// one and every seed with one byte of it changed: the damage a mutation does
/// first.
#[test]
fn every_seed_holds_whole_cut_and_changed() {
    let seeds = seeds();
    assert!(seeds.len() >= 14, "{} seeds", seeds.len());
    for (_, seed) in &seeds {
        objects::check(seed);
        for at in 0..seed.len() {
            objects::check(&seed[..at]);
            for byte in [b' ', b'(', b'Q', 0xFF] {
                let mut changed = seed.clone();
                changed[at] = byte;
                objects::check(&changed);
            }
        }
    }
}

/// The seeds reach what the target is for: every kind of object, on the page
/// and inside a form.
#[test]
fn the_seeds_draw_every_kind() {
    fn note(stream: &StreamObjects, inside: bool, kinds: &mut Vec<(&'static str, bool)>) {
        for object in &stream.objects {
            let kind = match &object.kind {
                ObjectKind::Path(_) => "path",
                ObjectKind::Text(_) => "text",
                ObjectKind::Image(_) => "image",
                ObjectKind::InlineImage { .. } => "inline image",
                ObjectKind::Shading { .. } => "shading",
                ObjectKind::Form(form) => {
                    if let Some(content) = &form.content {
                        note(content, true, kinds);
                    }
                    "form"
                }
            };
            kinds.push((kind, inside));
        }
    }
    let mut kinds = Vec::new();
    for (_, seed) in seeds() {
        let read = objects::read(&seed, ObjectDevice::new());
        note(&read.page, false, &mut kinds);
    }
    for kind in ["path", "text", "image", "inline image", "shading", "form"] {
        for inside in [false, true] {
            assert!(
                kinds.contains(&(kind, inside)),
                "{kind}, inside a form: {inside}"
            );
        }
    }
}
