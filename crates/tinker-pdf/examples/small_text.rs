//! Small text, hinted and not: the pictures a reviewer judges small text by.
//!
//! For each pixel size from 8 to 16, a page of three committed Liberation faces
//! (Sans, Serif and Mono, regular) set at that size and drawn at 72 dpi, so a
//! point is a pixel, is rendered four ways: with `RenderOptions::hinting` off
//! and set to the face's own programs (`Hinting::Font`), each antialiased and
//! monochrome (`RenderOptions::antialias`). Every render is written as a PNG
//! named for its size, setting and mode, into one directory. Nothing here
//! says which picture reads best: that judgement is H-65's
//! (`docs/design/hinting.md`), and these files are what it is made from.
//!
//! The faces are read from `crates/tinker-pdf-font/data/liberation/` by path,
//! so the example needs no feature, and are embedded whole: subsetting is
//! tested elsewhere, and a face's hinting programs are what this draws.
//!
//! Run: `cargo run -p tinker-pdf --example small_text [-- face.ttf ...]`,
//! where faces of your own, TrueType programs, take the Liberation faces'
//! place.

use std::path::PathBuf;

use tinker_pdf::{Document, DocumentBuilder, Hinting, RenderOptions};

/// What each face's line says: every lower-case letter, the digits, and the
/// round and straight capitals hinting treats differently.
const LINE: &str = "Hamburgefonstiv 0123456789 quick brown fox jumps";

/// The pixel sizes small text is read at.
const SIZES: std::ops::RangeInclusive<u32> = 8..=16;

fn main() {
    let faces = faces();
    let out = std::env::temp_dir().join("tinker-pdf-small-text");
    std::fs::create_dir_all(&out).expect("a directory in the temporary directory");

    let mut written = 0;
    for size in SIZES {
        let document = Document::open(page(&faces, f64::from(size))).expect("the page opens");
        let page = document.page(0).expect("a page");
        for (hinting, setting) in [(Hinting::Off, "unhinted"), (Hinting::Font, "hinted")] {
            for (antialias, mode) in [(true, "antialiased"), (false, "monochrome")] {
                let bitmap = page.render(&RenderOptions {
                    hinting,
                    antialias,
                    ..RenderOptions::default()
                });
                // A glyph its programs could not hint is drawn unhinted and
                // named, so a picture that is not what it says is never silent.
                for warning in &bitmap.warnings {
                    println!("warning   {size} px {setting} {mode}: {warning:?}");
                }
                let png = bitmap
                    .to_png()
                    .expect("a rendered page is always a picture");
                let path = out.join(format!("small-text-{size:02}px-{setting}-{mode}.png"));
                std::fs::write(&path, png).expect("a file in the temporary directory");
                println!("wrote     {}", path.display());
                written += 1;
            }
        }
    }
    println!(
        "small text: {written} PNGs, {} to {} px, hinting off and on, antialiased and monochrome, in {}",
        SIZES.start(),
        SIZES.end(),
        out.display()
    );
}

/// The faces to draw: the paths given, or the three committed Liberation faces.
fn faces() -> Vec<(String, Vec<u8>)> {
    let given: Vec<PathBuf> = std::env::args().skip(1).map(PathBuf::from).collect();
    let paths = if given.is_empty() {
        let liberation =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../tinker-pdf-font/data/liberation");
        ["LiberationSans", "LiberationSerif", "LiberationMono"]
            .iter()
            .map(|name| liberation.join(format!("{name}-Regular.ttf")))
            .collect()
    } else {
        given
    };
    paths
        .iter()
        .map(|path| {
            let bytes = std::fs::read(path).unwrap_or_else(|e| {
                eprintln!("{}: {e}", path.display());
                std::process::exit(1);
            });
            let name = path
                .file_stem()
                .map_or_else(|| "Face".to_owned(), |s| s.to_string_lossy().into_owned());
            (name, bytes)
        })
        .collect()
}

/// A page of one line for each face, each at `size` points.
fn page(faces: &[(String, Vec<u8>)], size: f64) -> Vec<u8> {
    let mut builder = DocumentBuilder::new();
    builder.set_subset_fonts(false);
    let mut resources = Vec::new();
    for (at, (name, program)) in faces.iter().enumerate() {
        let resource = format!("F{at}");
        if !builder.add_embedded_font(resource.as_bytes(), name.as_bytes(), program) {
            eprintln!("{name}: not a TrueType program this builder embeds");
            std::process::exit(1);
        }
        resources.push(resource);
    }
    let line_gap = size * 1.6;
    let height = line_gap * (faces.len() as f64 + 1.0);
    builder.add_page(size * 30.0, height, |page| {
        for (at, resource) in resources.iter().enumerate() {
            let baseline = height - line_gap * (at as f64 + 1.0);
            page.text(resource.as_bytes(), size, size, baseline, LINE);
        }
    });
    builder.finish()
}
