//! `tpdf show`: what stands at each place of a file that a path leads to, over the documents of
//! `testdata/`, as the engine finds it.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use tinker_pdf::{inspect, Document};

/// The PDF files of `testdata/` that no password seals, by name.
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

/// `tpdf show` with `path`, over `files`.
fn show(path: &str, files: &[&Path]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_tpdf"))
        .args(["show", path])
        .args(files)
        .output()
        .expect("tpdf runs")
}

/// **Each place is a line**: its path, the object it is where it is one, and its value; and a
/// path that leads nowhere in a file is a failure that says so.
#[test]
fn each_place_of_a_fixture_is_a_line() {
    let mut shown = 0;
    for file in files() {
        let doc = opened(&file);
        for path in [
            "Root/Pages/Count",
            "trailer",
            "Root/Pages",
            "pages/1/MediaBox",
            "pages/*/Resources/Font/*/BaseFont",
            "pages/*/Annots/*",
            "/*",
        ] {
            let findings = inspect::find(&doc, path).expect("a path that every document has");
            let lines = findings.found.iter().map(|found| {
                let value = inspect::spelled(&doc, &found.value);
                match found.object {
                    Some(object) => format!("{}  {object}  {value}\n", found.label),
                    None => format!("{}  {value}\n", found.label),
                }
            });
            let lines: String = lines.collect();
            let out = show(path, &[&file]);
            assert_eq!(
                String::from_utf8_lossy(&out.stdout),
                lines,
                "{path} of {file:?}"
            );
            let is_there = !findings.found.is_empty();
            assert_eq!(out.status.success(), is_there, "{path} of {file:?}");
            let said = String::from_utf8_lossy(&out.stderr);
            assert_eq!(
                said.contains(&format!("nothing at {path}")),
                !is_there,
                "{said}"
            );
            shown += findings.found.len();
        }
    }
    assert!(shown > 40, "{shown} places");
}

/// Several files are told apart by their names, an object is not told twice, and what is no path
/// is told by where it stops being one.
#[test]
fn files_objects_and_what_is_no_path() {
    let files = files();
    let (first, second) = (files[0].as_path(), files[1].as_path());
    let out = show("Root/Pages/Count", &[first, second]);
    let said = String::from_utf8(out.stdout).expect("ASCII");
    let line = |file: &Path| {
        let found = inspect::find(&opened(file), "Root/Pages/Count").expect("it is there");
        let count = found.found[0].value.as_int().expect("a number");
        format!("{}\n/Root/Pages/Count  {count}\n", file.display())
    };
    assert_eq!(said, line(first) + &line(second));

    let root = opened(first)
        .cos()
        .trailer()
        .get_ref(tinker_pdf::Name::ROOT)
        .expect("a catalog");
    let root = root.to_string();
    let out = show(&root, &[first]);
    let said = String::from_utf8(out.stdout).expect("ASCII");
    assert!(said.starts_with(&format!("{root}  << ")), "{said}");

    for (path, why) in [
        ("Root/#", "not an object path, at byte 5"),
        ("Root/Nothing", "nothing at /Root/Nothing"),
        (
            "Root/Type/Any",
            "/Root/Type holds nothing the next step names",
        ),
    ] {
        let out = show(path, &[first]);
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(said.contains(why), "{said}");
        assert_eq!(out.status.code(), Some(1), "{path}");
    }
    let out = show("Root", &[]);
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(
        said.contains("show needs a path and at least one file"),
        "{said}"
    );
}
