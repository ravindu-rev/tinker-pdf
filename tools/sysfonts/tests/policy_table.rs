//! The mapping policy's table (FT-13.3, `docs/design/system-fonts.md`, "The
//! policy"): a committed list of requests, each resolved against one fixed
//! list of described faces to the face its row names (`table/mod.rs`).
//!
//! The faces are values, as `tinker_pdf::describe_faces` hands them back
//! about a machine's installed fonts, so the table reads no file and runs
//! alike on every target.

mod table;

use tinker_pdf_sysfonts::resolve;

/// **Every name resolves to its face** (FT-13.3): each row of the table, a
/// request and the full name of the face it is to be drawn with or `None`,
/// resolves against the fixed list of faces to that face.
#[test]
fn every_name_resolves_to_its_face() {
    let rows = table::rows();
    let faces = table::faces();
    let mut wrong = Vec::new();
    for (what, query, expected) in &rows {
        let got = resolve(query, &faces).map(|at| {
            faces[at]
                .full_name
                .clone()
                .unwrap_or_else(|| format!("face {at}"))
        });
        if got.as_deref() != *expected {
            wrong.push(format!(
                "{what}: {query:?} resolved to {got:?}, not {expected:?}"
            ));
        }
    }
    assert!(
        wrong.is_empty(),
        "{} of {} rows:\n{}",
        wrong.len(),
        rows.len(),
        wrong.join("\n")
    );
    assert!(rows.len() >= 70, "the table holds every rule's rows");
}
