//! What cleaning does to the pages of the corpora, which is nothing that shows:
//! ROADMAP row ED-04, `docs/features/editing.md`, "Cleaning".
//!
//! `determinism.rs` holds a cleaned page to the bytes it drew over every fingerprint
//! fixture, all of them written by this repository. Here every page of a pinned part of
//! the corpora is drawn, its document is cleaned, saved and opened again, and the page
//! is drawn once more: the two pictures are the same bytes, and every `q` in it has its
//! `Q`.
//!
//! ```text
//! cargo xtask corpus-fetch
//! TINKER_CORPUS=$PWD/corpus/files TINKER_CORPUS_REQUIRED=1 \
//!   cargo test --release -p tinker-pdf --test content_clean_census -- --ignored --nocapture
//! ```
//!
//! **`RAN`/`SKIPPED` is printed on the first line**, because a census whose corpus is
//! missing is otherwise a passing test that read nothing. `TINKER_CORPUS` names the
//! directory of the corpora; the default is `corpus/files` beside the workspace. With
//! `TINKER_CORPUS_REQUIRED` set a missing or empty corpus fails rather than skips.
//!
//! # The part
//!
//! `corpus/corpora.lock` pins what the files are, and [`is_read`] which of them are
//! read: those the SHA-256 of whose path below the root begins with one byte in
//! [`ONE_IN`]. The same files are read on every machine, whatever order a directory
//! lists them in, and a corpus that is added changes nothing of the others' part.
//!
//! A file that does not open, or opens to no page, is counted and passed over. An
//! encrypted one is read where the empty password opens it, and is saved in the clear.
//!
//! # Whose doing it is
//!
//! A page that draws something else is drawn once more from the document saved as it
//! was, with nothing cleaned. Where that draws something else too, it is the writer's
//! doing and not the cleaning's. The census fails for both and says which.

use std::path::{Path, PathBuf};

use tinker_pdf::clean::{self, CleanOptions, CleanReport};
use tinker_pdf::{Document, DocumentEditor, RenderOptions, WriteMode, WriteOptions};
use tinker_pdf_content::filter::Operations;
use tinker_pdf_crypto::sha2::sha256;

mod written_support;
use written_support::rewritten;

/// Printed once when the census read the corpora.
const RAN: &str = "content-clean-census: RAN";

/// Printed once when it could not.
const SKIPPED: &str = "content-clean-census: SKIPPED";

/// One in how many files is read.
const ONE_IN: u8 = 16;

/// Whether the file at `path` below the root of the corpora is of the part read.
fn is_read(path: &str) -> bool {
    sha256(path.as_bytes())[0] % ONE_IN == 0
}

/// A document as the census reads it; `None` where it does not open to a page.
fn opened(bytes: Vec<u8>) -> Option<Document> {
    let document = Document::open(bytes).ok()?;
    if document.is_encrypted() {
        let _ = document.authenticate("");
    }
    (document.page_count() > 0).then_some(document)
}

/// The SHA-256 of each page as it is drawn, with its size; `None` of one that is not.
fn drawn(document: &Document) -> Vec<Option<[u8; 32]>> {
    let page = |at| {
        let picture = document.page(at)?.render(&RenderOptions::default());
        let mut spelled = picture.width.to_le_bytes().to_vec();
        spelled.extend_from_slice(&picture.data);
        Some(sha256(&spelled))
    };
    (0..document.page_count()).map(page).collect()
}

/// The document of `editor`, written whole.
fn saved(editor: &DocumentEditor) -> Vec<u8> {
    editor.save(&WriteOptions {
        mode: WriteMode::Rewrite,
        ..WriteOptions::default()
    })
}

/// How many `q` and how many `Q` the content of a page has.
fn saves(editor: &DocumentEditor, at: u32) -> (usize, usize) {
    let page = editor.page_ref(at).expect("the page");
    let parts = editor.page_contents(page).into_iter();
    let parts = parts.filter_map(|part| editor.stream_bytes(part));
    let content = parts.collect::<Vec<_>>().join(&b'\n');
    let mut operations = Operations::new(&content);
    let mut counted = (0, 0);
    while let Some(operation) = operations.next_operation() {
        match operation.operator {
            b"" => break,
            b"q" => counted.0 += 1,
            b"Q" => counted.1 += 1,
            _ => {}
        }
    }
    counted
}

/// What came of cleaning one document.
#[derive(Debug, Default, PartialEq, Eq)]
struct Cleaned {
    pages: usize,
    is_changed: bool,
    /// The pages, from zero, that draw something else after it, and those that draw
    /// something else saved with nothing cleaned.
    differ: Vec<usize>,
    differ_saved: Vec<usize>,
    /// The pages whose saves and restores are not as many.
    unbalanced: Vec<u32>,
}

/// The pages at which `after` is something else than `before`.
fn differing<T: PartialEq>(before: &[T], after: &[T]) -> Vec<usize> {
    let most = before.len().max(after.len());
    let is_other = |at: &usize| before.get(*at) != after.get(*at);
    (0..most).filter(is_other).collect()
}

/// `before`, cleaned: what came of it, and the document saved. A page a stream of which
/// stays as it was, too large to be cleaned, may keep its saves.
fn cleaned(before: &Document) -> (Cleaned, Vec<u8>) {
    let mut editor = before.editor();
    let report = clean::apply(&mut editor, &CleanOptions::default());
    let bytes = saved(&editor);
    let pictures = drawn(before);
    let after = opened(bytes.clone()).map(|after| drawn(&after));
    let differ = differing(&pictures, &after.unwrap_or_default());
    let differ_saved = match differ.is_empty() {
        true => Vec::new(),
        false => {
            let as_it_was = opened(saved(&before.editor()));
            let as_it_was = as_it_was.map(|document| drawn(&document));
            differing(&pictures, &as_it_was.unwrap_or_default())
        }
    };
    let is_odd = |at: &u32| {
        let (saves, restores) = saves(&editor, *at);
        saves != restores
    };
    let unbalanced = match report.left.is_empty() {
        true => (0..before.page_count()).filter(is_odd).collect(),
        false => Vec::new(),
    };
    let what = Cleaned {
        pages: pictures.len(),
        is_changed: report != CleanReport::default(),
        differ,
        differ_saved,
        unbalanced,
    };
    (what, bytes)
}

// ---- what is committed --------------------------------------------------------

/// The census finds nothing over the documents that are committed, and every one of
/// them has something to be cleaned.
#[test]
fn the_committed_documents_draw_the_same() {
    for (name, pages) in [
        ("simple-text.pdf", 3),
        ("form-fields.pdf", 1),
        ("outline-3level.pdf", 6),
    ] {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata");
        let input = std::fs::read(path.join(name)).expect(name);
        let before = opened(input.clone()).expect("it opens to a page");
        let (what, saved) = cleaned(&before);
        let found_nothing = Cleaned {
            pages,
            is_changed: true,
            ..Cleaned::default()
        };
        assert_eq!(what, found_nothing, "{name}");
        rewritten(name, &input, saved);
    }
}

/// And it sees a page that draws something else, one that is gone and a save without
/// its restore.
#[test]
fn a_page_that_draws_something_else_is_told() {
    let document = |contents: &[&str]| {
        let mut builder = tinker_pdf::DocumentBuilder::new();
        for content in contents {
            builder.add_page(50.0, 50.0, |page| page.raw(content.as_bytes()));
        }
        written_support::authored("pages told apart", builder.finish())
    };
    let before = document(&["9 9 9 9 re f", "q 1 g 0 0 9 9 re f"]);
    let after = document(&["9 9 9 9 re f", "q 0 g 0 0 9 9 re f Q q", "0 0 9 9 re f"]);
    let pictures = [&before, &after].map(drawn);
    assert_eq!(differing(&pictures[0], &pictures[0]), []);
    assert_eq!(differing(&pictures[0], &pictures[1]), [1, 2]);
    assert_eq!(differing(&pictures[1], &pictures[0][..1]), [1, 2]);
    assert_eq!(saves(&before.editor(), 1), (1, 0));
    assert_eq!(saves(&after.editor(), 1), (2, 1));
}

/// The part is what the paths say: one in sixteen, the same everywhere.
#[test]
fn the_part_is_pinned_by_the_paths() {
    let paths = (0..4096).map(|n| format!("pdfjs/test/pdfs/{n}.pdf"));
    let read: Vec<String> = paths.filter(|path| is_read(path)).collect();
    assert_eq!(read.len(), 258);
    let first = ["14.pdf", "18.pdf", "56.pdf"];
    let first = first.map(|name| format!("pdfjs/test/pdfs/{name}"));
    assert_eq!(read[..3], first);
}

// ---- the corpora --------------------------------------------------------------

/// Whether a missing corpus is a failure rather than a skip.
fn required() -> bool {
    std::env::var_os("TINKER_CORPUS_REQUIRED").is_some_and(|value| value != "0")
}

fn corpus_root() -> Option<PathBuf> {
    if let Some(named) = std::env::var_os("TINKER_CORPUS") {
        let path = PathBuf::from(named);
        return path.is_dir().then_some(path);
    }
    let guess = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../corpus/files")
        .canonicalize()
        .ok()?;
    guess.is_dir().then_some(guess)
}

fn pdfs_under(root: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let is_pdf = |path: &Path| {
            let extension = path.extension();
            extension.is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
        };
        if path.is_dir() {
            pdfs_under(&path, out);
        } else if is_pdf(&path) {
            out.push(path);
        }
    }
}

/// **Every page of the part draws after a cleaning what it drew.** Ignored by default:
/// it reads the fetched corpora.
#[test]
#[ignore = "reads the fetched corpora; run with --ignored --nocapture"]
fn census_of_the_corpus_pages_cleaned() {
    let mut files = Vec::new();
    if let Some(root) = corpus_root() {
        pdfs_under(&root, &mut files);
        let below = |path: &PathBuf| {
            let below = path.strip_prefix(&root).unwrap_or(path);
            below.to_string_lossy().replace('\\', "/")
        };
        files.retain(|path| is_read(&below(path)));
    }
    files.sort();
    if files.is_empty() {
        println!("{SKIPPED} (no corpus; set TINKER_CORPUS)");
        assert!(
            !required(),
            "TINKER_CORPUS_REQUIRED is set and there is no corpus at TINKER_CORPUS: this \
             census would have passed over nothing"
        );
        return;
    }
    println!("{RAN} over {} files", files.len());

    let (mut unread, mut changed, mut pages) = (0, 0, 0);
    let mut found = Vec::new();
    for path in &files {
        let Some(before) = std::fs::read(path).ok().and_then(opened) else {
            unread += 1;
            continue;
        };
        let (what, _) = cleaned(&before);
        pages += what.pages;
        changed += usize::from(what.is_changed);
        let mut tell = |what: String| found.push(format!("{}: {what}", path.display()));
        for page in &what.differ {
            tell(match what.differ_saved.contains(page) {
                true => format!("page {} draws something else once it is saved", page + 1),
                false => format!("page {} draws something else once it is cleaned", page + 1),
            });
        }
        for page in &what.unbalanced {
            tell(format!("page {} has a `q` or a `Q` too many", page + 1));
        }
    }
    println!(
        "{} files read, {unread} that do not open to a page; {pages} pages drawn twice; \
         {changed} files with something to clean",
        files.len() - unread
    );
    for one in &found {
        println!("  {one}");
    }
    assert!(found.is_empty(), "{} findings, listed above", found.len());
}
