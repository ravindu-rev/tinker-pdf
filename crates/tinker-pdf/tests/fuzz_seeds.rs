//! The `page_objects` fuzz target's committed seeds, replayed on stable through
//! the run the target makes (`fuzz/src/edits.rs`), each file it saves held to the
//! validate-on-save helper.

#[path = "../../../fuzz/src/edits.rs"]
mod edits;
mod written_support;
use written_support::Handed;

fn seeds() -> Vec<(String, Vec<u8>)> {
    let directory = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../fuzz/corpus/page_objects"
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

/// Every seed holds to what the target asserts, and the document it saves is one
/// a reader can hold to the standard.
#[test]
fn every_seed_holds() {
    let seeds = seeds();
    assert!(seeds.len() >= 16, "{} seeds", seeds.len());
    for (name, seed) in &seeds {
        let run = edits::check(seed);
        let handed = Handed::from(&run.saved).with_copies(run.editor.copies());
        written_support::rewritten(name, &run.built, handed);
    }
}

/// So does every beginning of one, which is what an input cut short asks for.
#[test]
fn every_beginning_of_a_seed_holds() {
    for (_, seed) in seeds() {
        for end in 0..seed.len() {
            edits::check(&seed[..end]);
        }
    }
}

/// So does every seed with a byte of it changed, the damage a mutation does
/// first.
#[test]
fn every_seed_holds_with_a_byte_changed() {
    for (_, seed) in seeds() {
        for at in 0..seed.len() {
            let mut changed = seed.clone();
            changed[at] ^= 0x15;
            edits::check(&changed);
        }
    }
}

/// The seeds make what the target is for: every kind of edit, to what the page
/// draws and to what a form on it does, and a list that is refused.
#[test]
fn the_seeds_make_every_edit() {
    let edits: Vec<(&str, bool, bool)> = seeds()
        .iter()
        .flat_map(|(_, seed)| edits::check(seed).edits)
        .collect();
    for kind in [
        "remove",
        "matrix",
        "fill",
        "stroke",
        "blend",
        "dash",
        "text",
        "font",
        "move",
        "copy",
        "operators",
    ] {
        for inside in [false, true] {
            assert!(
                edits.contains(&(kind, inside, true)),
                "{kind}, inside a form: {inside}"
            );
        }
    }
    assert!(edits.iter().any(|&(_, _, made)| !made), "a list is refused");
}
