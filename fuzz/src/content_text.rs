//! The `content_text` target's run: an annotated content text
//! (`docs/features/creation.md`, *Pages from text*) made into pages.
//!
//! The input is the text, whole, and may name three small files, [`FILES`].
//!
//! The file reads `std`, `tinker_pdf` and `tinker_pdf_cos` alone, so
//! `crates/tinker-pdf/tests/hostile_input.rs` includes it by path and holds
//! the corpus, and the corpus damaged, to it on stable, as the target runs it.

use tinker_pdf::{ContentTextError, ContentTextProblem, Document, DocumentBuilder, LadderLevel};
use tinker_pdf_cos::pages;

/// The files a text may name, by the names it has for them: a face with a
/// glyph for every character of Latin 1, a JPEG and a GIF of a few pixels.
pub const FILES: [(&str, &[u8]); 3] = [
    (
        "face.ttf",
        include_bytes!("../../crates/tinker-pdf-font/tests/woff/synthetic-2.ttf"),
    ),
    (
        "photo.jpg",
        include_bytes!("../../crates/tinker-pdf/tests/cbz/source/page3.jpg"),
    ),
    (
        "plan.gif",
        include_bytes!("../../crates/tinker-pdf-filters/tests/images/gif/pillow-palette-13x7.gif"),
    ),
];

/// The most pages of a document whose content is made a text again.
const AGAIN: usize = 64;

fn file(name: &str) -> Result<Vec<u8>, &'static str> {
    let held = FILES.iter().find(|(file, _)| *file == name);
    held.map(|(_, bytes)| bytes.to_vec()).ok_or("there is none")
}

/// Makes pages of `text` and answers how many, or the slip it is refused for;
/// and asserts what holds of either, which the target's header states.
pub fn exercise(text: &[u8]) -> Result<usize, ContentTextError> {
    let mut builder = DocumentBuilder::new();
    let made = builder.add_content_text(text, file);
    let bytes = builder.finish();
    let made = match made {
        Ok(pages) => pages,
        Err(slip) => {
            let ends = text.iter().filter(|byte| matches!(byte, b'\r' | b'\n'));
            let lines = ends.count() + 1;
            assert!((1..=lines).contains(&slip.line), "{slip}: of {lines} lines");
            assert!(
                bytes == DocumentBuilder::new().finish(),
                "{slip}: something of the text is in the document"
            );
            return Err(slip);
        }
    };

    let document = Document::open(bytes).expect("a document made of a text opens");
    assert_eq!(document.ladder_level(), LadderLevel::Trust);
    assert_eq!(document.page_count() as usize, made);
    assert_eq!(document.validate(), []);
    let held = pages::collect(document.cos());
    for page in held.iter().take(AGAIN) {
        let mut alone = b"%@media 0 0 1 1\n%@page\n".to_vec();
        alone.extend_from_slice(&pages::content_bytes(document.cos(), page));
        let again = DocumentBuilder::new().add_content_text(&alone, file);
        match again.map_err(|slip| slip.problem) {
            Ok(1) | Err(ContentTextProblem::UnknownResource { .. }) => {}
            again => panic!("a page's content is no page: {again:?}"),
        }
    }
    Ok(made)
}
