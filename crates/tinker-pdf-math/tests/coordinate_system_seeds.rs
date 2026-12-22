//! The committed seeds of `fuzz/fuzz_targets/coordinate_system.rs`, replayed on
//! stable.
//!
//! The target needs nightly, so nothing would read `fuzz/corpus/coordinate_system/`
//! unless somebody ran `cargo fuzz`, and a seed the reader stops at its first
//! clause reads as coverage it is not. A seed's name says what it is for: one
//! that begins `refused-` is refused, and every other gives a system that takes
//! a place there and back.

use std::path::Path;

use tinker_pdf_math::geo::System;

#[test]
fn every_seed_does_what_its_name_says() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/corpus/coordinate_system");
    let mut seeds = 0;
    for entry in std::fs::read_dir(&dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display())) {
        let path = entry.expect("a directory entry").path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{name}: {e}"));
        let system = match System::parse(&text) {
            Ok(system) => system,
            Err(error) => {
                assert!(name.starts_with("refused-"), "{name}: {error}");
                seeds += 1;
                continue;
            }
        };
        assert!(!name.starts_with("refused-"), "{name} is read");
        // Somewhere near the middle of each map, by its own numbers.
        let middle = [0.6, -0.6, 1.4, -1.4]
            .into_iter()
            .flat_map(|latitude| [-1.6, -0.7, 0.0, 0.06, 0.45, 2.0].map(|east| [latitude, east]))
            .find_map(|place| {
                let back = system.place(system.coordinates(place)?)?;
                Some((place, back))
            });
        let (place, back) = middle.unwrap_or_else(|| panic!("{name} holds no place"));
        let missed = (place[0] - back[0]).abs() + (place[1] - back[1]).abs();
        assert!(missed < 1e-9, "{name}: {place:?} comes back as {back:?}");
        seeds += 1;
    }
    assert!(seeds > 30, "{seeds} seeds");
}
