//! A computed property with no layout consumer **does not compile**.
//!
//! Gap 31's decision 5 is the device its whole reflowable scope was accepted
//! on: *a property is a parser variant only when a consumer exists*, enforced
//! by three exhaustive `match`es in `tinker-pdf-css` so that a property parsed
//! and never cascaded is `error[E0004]`.
//!
//! That guard stops one milestone short of the page. Gap 31's milestone 6
//! recorded the debt itself — *"nothing consumes any of this, which is
//! milestone 7's and milestone 8's"* — and the gap it leaves is the same
//! failure one level up: a property can be parsed, cascaded, written into
//! `ComputedStyle`, and then read by nobody. The book still renders. It
//! renders slightly differently, and nobody can tell by looking.
//!
//! `style::consume` closes it by destructuring `ComputedStyle` with **no
//! `..`**, and this file is the proof that the destructure is load-bearing
//! rather than a style choice.
//!
//! # How it can be a real build rather than a sketch
//!
//! `tinker-pdf-css` has an empty DAG allow-list, no third-party dependency and
//! no build script, so the whole crate compiles with a bare `rustc` — which is
//! what made milestone 6's proof possible. This one adds two steps: compile the
//! css crate to metadata, and the **real** `tinker-pdf-unicode` beside it,
//! against the tables its own build script wrote, then compile the **real**
//! `style.rs` and `metrics.rs` against both with `--extern`. Nothing here is a
//! copy of the pattern; the file that fails to build is the file that ships.
//!
//! # Four builds, and three of them are controls
//!
//! - **The pristine pair compiles.** Without this, a harness that wrote a
//!   broken tree — a bad path, a `rustc` that is not on `PATH`, an `OUT_DIR`
//!   that does not hold the generated tables — would report every injection as
//!   *"the build failed"*, which is the answer they are asserting, and the
//!   whole file would pass while proving nothing. Gap 20's finding, arriving
//!   through a harness instead of through CI.
//! - **The same field with a binding supplied compiles.** Otherwise the
//!   failure below is true of any edit at all, and *"the build broke"* is not
//!   *"the build broke because the property has no consumer"*.
//! - **The field with no binding fails, and fails with `E0027`.** A build that
//!   failed for some other reason would pass a test that only asked whether it
//!   failed.
//! - **And the error names the field**, so a future reader knows which one.

use std::path::{Path, PathBuf};
use std::process::Command;

/// Where the anchors live.
const FIELD_ANCHOR: &str = "// <<< the layout proof injects a field directly above this line >>>";
const INITIAL_ANCHOR: &str = "// <<< the layout proof's initial value goes here >>>";
const BINDING_ANCHOR: &str = "// <<< the layout proof's binding goes here >>>";

/// The property injected, and it is not an arbitrary one.
///
/// `writing-mode` is in `UNSUPPORTED_PROPERTIES` today — `css-writing-modes-3`,
/// and genuinely unimplemented because vertical text needs a block flow that
/// runs across the page, which this layout's columns do not. So the defect is
/// the exact edit somebody will make when that arrives: promote the name out
/// of the unsupported list, add the variant, add the three `match` arms the
/// css crate demands, add the field — and stop, one door short of the page.
///
/// It was `hyphens` until October 2026's eighth wave gave `hyphens` its field
/// and its consumer, at which point the injected field became a duplicate and
/// both controls below failed for that reason instead — which is the controls
/// doing their job.
const FIELD: &str = "    pub writing_mode: bool,";
const INITIAL: &str = "            writing_mode: false,";
const BINDING: &str = "        writing_mode,";

fn css_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates/")
        .join("tinker-pdf-css")
}

fn layout_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn rustc() -> Command {
    Command::new(std::env::var("RUSTC").unwrap_or_else(|_| "rustc".to_string()))
}

/// Replaces an anchor, and panics if it was not there exactly once.
///
/// A silent no-op would make every injection a copy of the pristine build, and
/// every one of them would report success. Gap 31 milestone 5 lost a whole pass
/// to guessed anchors; this one refuses to guess.
fn inject(source: &str, anchor: &str, line: &str) -> String {
    assert_eq!(
        source.matches(anchor).count(),
        1,
        "the anchor `{anchor}` is not in the source exactly once"
    );
    source.replace(anchor, &format!("{}\n{anchor}", line.trim_end()))
}

/// Compiles `tinker-pdf-css` — with or without the extra field — to metadata,
/// and answers where the `.rmeta` landed.
fn build_css(name: &str, with_field: bool) -> PathBuf {
    let root = css_root();
    let scratch = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let src = scratch.join("src");
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&src).expect("the scratch directory");
    // Enumerated rather than listed, and that is a correction rather than a
    // tidying. The list used to be seven names in a literal, and milestone 9
    // added `font_face.rs` to the crate — so this proof stopped building at
    // all, with an error about a module the temporary copy did not have. A
    // proof that breaks when the crate grows is a proof somebody eventually
    // deletes.
    //
    // `cascade.rs` and `style.rs` are the two this test rewrites, so they are
    // skipped here and written below.
    let rewritten = ["cascade.rs", "style.rs"];
    let mut copied = Vec::new();
    for entry in std::fs::read_dir(root.join("src")).expect("the css source directory") {
        let entry = entry.expect("a directory entry");
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.ends_with(".rs") || rewritten.contains(&name.as_str()) {
            continue;
        }
        std::fs::write(src.join(&name), read(&entry.path())).expect("write");
        copied.push(name);
    }
    assert!(
        copied.iter().any(|n| n == "lib.rs"),
        "the crate root was copied: {copied:?}"
    );
    // What the source has included.
    let quotes = scratch.join("data/quotes");
    std::fs::create_dir_all(&quotes).expect("the scratch directory");
    let table = read(&root.join("data/quotes/quotes.txt"));
    std::fs::write(quotes.join("quotes.txt"), table).expect("write");
    let mut cascade = read(&root.join("src/cascade.rs"));
    if with_field {
        cascade = inject(&cascade, FIELD_ANCHOR, FIELD);
        cascade = inject(&cascade, INITIAL_ANCHOR, INITIAL);
    }
    std::fs::write(src.join("cascade.rs"), cascade).expect("write");

    let output = rustc()
        .args(["--edition", "2021"])
        .args(["--crate-type", "lib"])
        .args(["--crate-name", "tinker_pdf_css"])
        .arg("--emit=metadata")
        .arg("--out-dir")
        .arg(&scratch)
        .arg(src.join("lib.rs"))
        .output()
        .expect(
            "rustc could not be run. It is not optional and this test does not skip: a proof \
             that quietly does not run reads exactly like a proof that passed",
        );
    assert!(
        output.status.success(),
        "the css crate did not build, so nothing below proves anything:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    scratch.join("libtinker_pdf_css.rmeta")
}

/// Compiles the real `tinker-pdf-unicode` to metadata, once for each scratch
/// name, and answers where the `.rmeta` landed.
///
/// Every module of it, verbatim: its `unicode.rs` is
/// `include!(concat!(env!("OUT_DIR"), "/ucd.rs"))`, and the child compiler is
/// handed the directory that crate's own build script wrote the tables to,
/// which cargo gives this crate's build script and that script gives this
/// test (`TINKER_PDF_UNICODE_OUT_DIR`), so the build reads the real tables
/// rather than a stand-in for them.
fn build_unicode(name: &str) -> PathBuf {
    let scratch = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch).expect("the scratch directory");
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates/")
        .join("tinker-pdf-unicode");
    let output = rustc()
        .args(["--edition", "2021"])
        .args(["--crate-type", "lib"])
        .args(["--crate-name", "tinker_pdf_unicode"])
        .arg("--emit=metadata")
        .arg("--out-dir")
        .arg(&scratch)
        .arg(root.join("src/lib.rs"))
        .env("OUT_DIR", env!("TINKER_PDF_UNICODE_OUT_DIR"))
        .output()
        .expect("rustc could not be run");
    assert!(
        output.status.success(),
        "the unicode crate did not build, so nothing below proves anything:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    scratch.join("libtinker_pdf_unicode.rmeta")
}

/// Compiles the real layout modules against a given css and the real
/// unicode crate, and answers whether it built and what it said.
fn build_layout(name: &str, css: &Path, with_binding: bool) -> (bool, String) {
    let root = layout_root();
    let scratch = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let src = scratch.join("src");
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&src).expect("the scratch directory");

    // The two real files, verbatim but for the one anchor.
    std::fs::write(src.join("metrics.rs"), read(&root.join("src/metrics.rs"))).expect("write");
    let mut style = read(&root.join("src/style.rs"));
    if with_binding {
        style = inject(&style, BINDING_ANCHOR, BINDING);
    }
    std::fs::write(src.join("style.rs"), style).expect("write");
    // A root that declares exactly the modules `style.rs` reaches for, the
    // line breaker re-exported as the real crate root re-exports it. It is
    // three lines because everything with any behaviour in it is a real file.
    std::fs::write(
        src.join("lib.rs"),
        "pub mod metrics;\npub mod style;\npub use tinker_pdf_unicode::uax14;\n",
    )
    .expect("write");
    let unicode = build_unicode(&format!("{name}-unicode"));

    let output = rustc()
        .args(["--edition", "2021"])
        .args(["--crate-type", "lib"])
        .args(["--crate-name", "tinker_pdf_layout"])
        .arg("--emit=metadata")
        .arg("--extern")
        .arg(format!("tinker_pdf_css={}", css.display()))
        .arg("--extern")
        .arg(format!("tinker_pdf_unicode={}", unicode.display()))
        .arg("--out-dir")
        .arg(&scratch)
        .arg(src.join("lib.rs"))
        .output()
        .expect("rustc could not be run");
    (
        output.status.success(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

/// The control: the tree as it stands builds.
#[test]
fn the_unmodified_pair_builds() {
    let css = build_css("layout-proof-pristine-css", false);
    let (ok, stderr) = build_layout("layout-proof-pristine", &css, false);
    assert!(
        ok,
        "the unmodified crates did not build, so nothing else here proves anything:\n{stderr}"
    );
}

/// The second control: the same field, with a binding, builds.
///
/// Without this the failure below would be true of any edit, and the file
/// would be asserting that `rustc` can fail rather than that decision 5 holds.
#[test]
fn the_same_field_with_a_binding_builds() {
    let css = build_css("layout-proof-supplied-css", true);
    let (ok, stderr) = build_layout("layout-proof-supplied", &css, true);
    assert!(
        ok,
        "a field with a binding did not build, so the failure below is about something \
         else:\n{stderr}"
    );
}

/// The proof: a cascaded property that layout does not read fails the
/// **build**, by name.
#[test]
fn a_computed_field_with_no_layout_consumer_does_not_build() {
    let css = build_css("layout-proof-defect-css", true);
    let (ok, stderr) = build_layout("layout-proof-defect", &css, false);
    assert!(
        !ok,
        "a property that is cascaded and never laid out compiled, which is decision 5 not \
         holding one milestone past the crate that invented it"
    );
    assert!(
        stderr.contains("E0027"),
        "the build failed for some other reason than a pattern that does not mention a \
         field:\n{stderr}"
    );
    assert!(
        stderr.contains("writing_mode"),
        "the error does not name the field that was added:\n{stderr}"
    );
}
