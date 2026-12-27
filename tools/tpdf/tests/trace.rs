//! `tpdf trace`: the device calls of a document's pages as one XML document, over the
//! documents of `testdata/`, as the engine writes them.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use tinker_pdf::{Document, TraceOptions, TraceWriter};

/// The PDF files of `testdata/` that no password seals.
fn files() -> Vec<PathBuf> {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata");
    let entries = std::fs::read_dir(directory).expect("the fixtures");
    let mut files: Vec<PathBuf> = entries
        .map(|entry| entry.expect("an entry").path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "pdf"))
        .filter(|path| !opened(path).is_encrypted())
        .collect();
    files.sort();
    assert!(files.len() > 3, "{files:?}");
    files
}

fn opened(path: &Path) -> Document {
    let bytes = std::fs::read(path).expect("a fixture");
    Document::open(bytes).expect("it opens")
}

fn trace(args: &[&str], files: &[&Path]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_tpdf"))
        .arg("trace")
        .args(args)
        .args(files)
        .output()
        .expect("tpdf runs")
}

/// The engine's trace of the pages at `pages`.
fn traced(document: &Document, options: &TraceOptions, pages: &[u32]) -> String {
    let mut writer = TraceWriter::new(options.clone(), Vec::new());
    for index in pages {
        let page = document.page(*index).expect("a page");
        writer.page(&page).expect("memory takes it");
    }
    String::from_utf8(writer.finish().expect("memory takes it")).expect("text")
}

/// **Every fixture's trace is the engine's**, all of its pages in one document, with
/// what each flag adds or leaves out.
#[test]
fn a_fixtures_trace_is_the_engines() {
    for file in files() {
        let document = opened(&file);
        let every: Vec<u32> = (0..document.page_count()).collect();
        let whole = TraceOptions::default();
        let mut boxes = TraceOptions::default();
        boxes.parameters = false;
        let mut glyphs = TraceOptions::default();
        (glyphs.glyphs, glyphs.annotations) = (true, false);
        for (args, options, pages) in [
            (&[][..], &whole, &every[..]),
            (&["--boxes", "--page", "1"], &boxes, &[0]),
            (&["--glyphs", "--no-annotations"], &glyphs, &every),
        ] {
            let out = trace(args, &[&file]);
            assert!(out.status.success(), "{args:?} {file:?}: {out:?}");
            assert_eq!(out.stderr, b"", "{args:?} {file:?}");
            let printed = String::from_utf8(out.stdout).expect("UTF-8");
            assert_eq!(
                printed,
                traced(&document, options, pages),
                "{args:?} {file:?}"
            );
        }
    }
}

/// A face given for a font that the file does not carry is what its glyphs are drawn
/// by, and so what their boxes are of.
#[test]
fn a_face_that_is_given_has_the_boxes() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let faces = root.join("crates/tinker-pdf-font/data/liberation");
    let faces = faces.to_str().expect("a path of the tree");
    let file = root.join("testdata/simple-text.pdf");
    let out = trace(&["--boxes", "--fonts", faces], &[&file]);
    assert!(out.status.success(), "{out:?}");
    let printed = String::from_utf8(out.stdout).expect("UTF-8");
    let glyphs = printed.lines().filter(|line| line.starts_with("<glyph "));
    let (blanks, letters): (Vec<&str>, Vec<&str>) =
        glyphs.partition(|line| line.contains(" text=\" \""));
    assert!(letters.len() > 9 && !blanks.is_empty(), "{printed}");
    let has_a_box = |line: &&str| line.contains(" bounds=\"");
    assert!(letters.iter().all(has_a_box), "{printed}");
    assert!(!blanks.iter().any(has_a_box), "{printed}");
}

/// It takes one file, since what it prints is a document, and no flag of another
/// command's.
#[test]
fn what_it_does_not_take_is_refused() {
    let files = files();
    let two = trace(&[], &[&files[0], &files[1]]);
    let said = String::from_utf8_lossy(&two.stderr).into_owned();
    assert_eq!(
        said,
        "tpdf: trace prints the calls of one file and was given 2\n"
    );
    assert_eq!((two.status.code(), two.stdout.len()), (Some(1), 0));
    let json = trace(&["--json"], &[&files[0]]);
    assert_eq!(json.stderr, b"tpdf: trace takes no --json\n");
    assert_eq!(json.stdout, b"");
}
