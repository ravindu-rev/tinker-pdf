//! Compiles the vendored operator dictionary, and the vendored hyphenation
//! dictionaries under the `hyphenation` feature.
//!
//! The operator dictionary (`data/mathml-operators/operator-dictionary.xml`,
//! THIRDPARTY.md) is what a formula's operators are by default: `operators`
//! reads each character's entries and writes them to `OUT_DIR` as runs of
//! neighbouring characters that say the same, which
//! `src/math/operators.rs` includes. An entry it cannot read fails the build
//! by name.
//!
//! The Unicode Character Database tables line breaking and casing read are
//! `tinker-pdf-unicode`'s, compiled by that crate's own `build.rs`.
//!
//! Each vendored pattern file (`data/hyphenation-<tag>/hyph-<tag>.tex`,
//! THIRDPARTY.md) is read and compiled by `src/hyphenate/compile.rs` —
//! included below by path, so the reader is the one `Dictionary::parse` runs
//! at run time — into its four arrays, which are written to `OUT_DIR` and
//! included by `hyphenation.rs`'s registry with `include_bytes!`. A file the
//! reader refuses, or one whose header states no typesetting minimums, fails
//! the build by name. Without the feature nothing is compiled or written, so
//! the default build reads no hyphenation dictionary and carries none.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

/// The pattern-file reader and trie builder the crate's `hyphenate` module
/// uses, by path. Not every item it has is needed here.
#[allow(dead_code)]
#[path = "src/hyphenate/compile.rs"]
mod hyphenation_compile;

/// The vendored dictionaries: the tag each tree and file is named by, and the
/// language tag the table is found by (`docs/design/hyphenation.md`).
const DICTIONARIES: [(&str, &str); 8] = [
    ("af", "af"),
    ("cu", "cu"),
    ("en-gb", "en-GB"),
    ("ga", "ga"),
    ("nl", "nl"),
    ("pl", "pl"),
    ("pt", "pt"),
    ("sk", "sk"),
];

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    // Where `tinker-pdf-unicode`'s build script wrote its tables, for
    // `tests/uncascaded_field_does_not_build.rs`, which compiles that crate's
    // real modules against them before this crate's `style.rs`.
    if let Ok(tables) = std::env::var("DEP_TINKER_PDF_UNICODE_OUT_DIR") {
        println!("cargo:rustc-env=TINKER_PDF_UNICODE_OUT_DIR={tables}");
    }
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets this"));
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").expect("cargo sets this"));
    operators(&manifest, &out_dir);
    println!("cargo:rerun-if-changed=src/hyphenate/compile.rs");
    if std::env::var_os("CARGO_FEATURE_HYPHENATION").is_some() {
        hyphenation(&manifest, &out_dir);
    }
}

/// An operator's properties as the compiled table holds them: the space before
/// and after, in eighteenths of an em, and a bit for each of `stretchy`,
/// `symmetric`, `largeop`, `movablelimits`, `fence` and `separator`.
type Class = (u8, u8, u8);

/// Compiles the operator dictionary into `math_operators.rs`: `CLASSES`, what
/// an entry can say; `RUNS`, each `(first, count, form, class)`, the
/// characters from `first` on that say the same in one form, in the order of
/// form and character; and `STRINGS`, the operators of two characters. Forms
/// are numbered as `math::operators::Form` is: infix, prefix, postfix.
fn operators(manifest: &Path, out_dir: &Path) {
    const FILE: &str = "data/mathml-operators/operator-dictionary.xml";
    println!("cargo:rerun-if-changed={FILE}");
    let path = manifest.join(FILE);
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| {
        panic!(
            "the operator dictionary is missing: {} ({e})",
            path.display()
        )
    });
    let attribute = |tag: &str, name: &str| -> Option<String> {
        let at = tag.find(&format!(" {name}=\""))? + name.len() + 3;
        let rest = &tag[at..];
        Some(rest[..rest.find('"')?].to_owned())
    };
    let mut classes: Vec<Class> = Vec::new();
    let mut singles: BTreeMap<(u8, u32), u8> = BTreeMap::new();
    let mut strings: Vec<(String, u8, u8)> = Vec::new();
    for line in text.lines().filter(|line| line.starts_with("<character ")) {
        let mut tags = line.split("<operator-dictionary");
        let head = tags.next().unwrap_or_default();
        let characters: Vec<u32> = attribute(head, "dec")
            .unwrap_or_else(|| panic!("a character with no dec: {line}"))
            .split('-')
            .map(|dec| {
                dec.parse()
                    .unwrap_or_else(|e| panic!("{dec}: {e} in {line}"))
            })
            .collect();
        for tag in tags {
            // A space first, so that one attribute's name is never found in
            // the end of another's.
            let tag = format!(" {}", tag.trim_start());
            let space = |name: &str| -> u8 {
                attribute(&tag, name)
                    .and_then(|value| value.parse().ok())
                    .unwrap_or_else(|| panic!("no {name} in {line}"))
            };
            let mut properties = 0u8;
            for (bit, name) in [
                "stretchy",
                "symmetric",
                "largeop",
                "movablelimits",
                "fence",
                "separator",
            ]
            .into_iter()
            .enumerate()
            {
                match attribute(&tag, name).as_deref() {
                    Some("true") => properties |= 1 << bit,
                    Some("false") | None => {}
                    Some(other) => panic!("{name} is {other} in {line}"),
                }
            }
            let class = (space("lspace"), space("rspace"), properties);
            let class = classes
                .iter()
                .position(|known| *known == class)
                .unwrap_or_else(|| {
                    classes.push(class);
                    classes.len() - 1
                }) as u8;
            let form = match attribute(&tag, "form").as_deref() {
                Some("infix") => 0,
                Some("prefix") => 1,
                Some("postfix") => 2,
                other => panic!("form is {other:?} in {line}"),
            };
            match characters.as_slice() {
                [only] => {
                    assert!(
                        singles.insert((form, *only), class).is_none(),
                        "two entries of one form: {line}"
                    );
                }
                [_, _] => strings.push((
                    characters
                        .iter()
                        .map(|c| char::from_u32(*c).unwrap_or_else(|| panic!("{c} in {line}")))
                        .collect(),
                    form,
                    class,
                )),
                _ => panic!("an operator of neither one character nor two: {line}"),
            }
        }
    }
    let mut runs: Vec<(u32, u8, u8, u8)> = Vec::new();
    for ((form, c), class) in singles {
        match runs.last_mut() {
            Some((first, count, run_form, run_class))
                if *run_form == form
                    && *run_class == class
                    && *first + u32::from(*count) == c
                    && *count < u8::MAX =>
            {
                *count += 1;
            }
            _ => runs.push((c, 1, form, class)),
        }
    }
    let mut out = String::from(
        "// Generated by build.rs from the vendored operator dictionary. Do not edit.\n",
    );
    let _ = writeln!(
        out,
        "pub(super) static CLASSES: [(u8, u8, u8); {}] = {classes:?};",
        classes.len()
    );
    let _ = writeln!(
        out,
        "pub(super) static RUNS: [(u32, u8, u8, u8); {}] = {runs:?};",
        runs.len()
    );
    let _ = writeln!(
        out,
        "pub(super) static STRINGS: [(&str, u8, u8); {}] = {strings:?};",
        strings.len()
    );
    let target = out_dir.join("math_operators.rs");
    std::fs::write(&target, out)
        .unwrap_or_else(|e| panic!("{} could not be written ({e})", target.display()));
}

/// Compiles every vendored hyphenation dictionary into `OUT_DIR`: four array
/// files each, and `hyphenation.rs`, the registry `crate::hyphenate`
/// includes.
///
/// The arrays go out as files and come back with `include_bytes!` rather
/// than as array literals in the registry: the eight tables are about a
/// hundred thousand nodes, and a literal of that size is compile time spent
/// on every build of the feature for nothing a byte string does not do.
fn hyphenation(manifest: &Path, out_dir: &Path) {
    let mut statics = String::new();
    let mut tables = String::new();
    for (name, serves) in DICTIONARIES {
        let relative = format!("data/hyphenation-{name}/hyph-{name}.tex");
        println!("cargo:rerun-if-changed={relative}");
        let path = manifest.join(&relative);
        let text = std::fs::read_to_string(&path).unwrap_or_else(|e| {
            panic!(
                "the vendored dictionary is missing: {} ({e})",
                path.display()
            )
        });
        let source = hyphenation_compile::read(&text)
            .unwrap_or_else(|e| panic!("{relative} does not read: {e}"));
        let minimums = source
            .minimums
            .unwrap_or_else(|| panic!("{relative} states no typesetting minimums"));
        let compiled = hyphenation_compile::compile(&source, minimums)
            .unwrap_or_else(|e| panic!("{relative} does not compile: {e}"));
        for (part, bytes) in [
            ("alphabet", &compiled.alphabet),
            ("nodes", &compiled.nodes),
            ("offsets", &compiled.offsets),
            ("values", &compiled.values),
        ] {
            let file = out_dir.join(format!("hyph-{name}.{part}"));
            std::fs::write(&file, bytes)
                .unwrap_or_else(|e| panic!("{} could not be written ({e})", file.display()));
        }
        let constant = name.replace('-', "_").to_ascii_uppercase();
        let array = |part: &str| {
            format!("include_bytes!(concat!(env!(\"OUT_DIR\"), \"/hyph-{name}.{part}\"))")
        };
        let _ = writeln!(
            statics,
            "/// `{relative}`: {} letters, {} patterns, {} published words.\n\
             static {constant}: Dictionary = Dictionary::from_static(\n    ({}, {}, {}, {}),\n    \
             {},\n    ({}, {}),\n);",
            compiled.alphabet.len() / 4,
            source.patterns.len(),
            source.exceptions.len(),
            array("alphabet"),
            array("nodes"),
            array("offsets"),
            array("values"),
            compiled.longest,
            compiled.left,
            compiled.right,
        );
        let _ = writeln!(
            tables,
            "    Table {{\n        name: \"{name}\",\n        language: \"{serves}\",\n        \
             dictionary: &{constant},\n    }},"
        );
    }
    let registry = format!(
        "// Generated by build.rs from the vendored hyphenation dictionaries. Do not edit.\n\
         {statics}\n\
         /// Every table this build carries, in the order the design lists them.\n\
         static TABLES: &[Table] = &[\n{tables}];\n"
    );
    let target = out_dir.join("hyphenation.rs");
    std::fs::write(&target, registry)
        .unwrap_or_else(|e| panic!("{} could not be written ({e})", target.display()));
}
