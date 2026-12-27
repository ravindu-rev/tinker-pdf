//! Compiles the tables of the PDF Association's object model
//! (`data/grammar/tables.tsv`, THIRDPARTY.md) into static ones, which
//! `src/validate/grammar.rs` reads.
//!
//! Each cell is kept as it is published, the note of a line among them, and each
//! text once however many cells have it. What is not the shape the file says of
//! itself stops the build rather than being passed over, because a table that has
//! silently lost a line is one whose rule nobody would miss:
//!
//! - a line that is no comment, no heading of a type and no twelve cells behind a
//!   number;
//! - a line under no type, and a type that comes twice or out of its order;
//! - a count other than the ones the file states of each version.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

const TABLES: &str = "data/grammar/tables.tsv";

/// The versions there is a table of, in the order of their bits.
const VERSIONS: usize = 9;

/// A type of object: the versions that have it with no key, and its lines, each with the
/// versions whose table has it.
struct Type<'t> {
    name: &'t str,
    without_keys: u16,
    lines: Vec<(u16, Vec<&'t str>)>,
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed={TABLES}");
    let root = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets it"));
    let path = root.join(TABLES);
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{} could not be read: {error}", path.display()));
    let types = types(&text);
    counted(&text, &types);
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("cargo sets it"));
    write(&out.join("grammar_tables.rs"), &types);
}

/// The versions that `number`, in hexadecimal, is of.
fn versions(number: &str) -> u16 {
    let bits = u16::from_str_radix(number, 16).unwrap_or(0);
    assert!(
        bits != 0 && bits < 1 << VERSIONS,
        "{number} is of no version there is"
    );
    bits
}

fn types(text: &str) -> Vec<Type<'_>> {
    let mut types: Vec<Type<'_>> = Vec::new();
    let mut lines = text.lines().skip_while(|line| line.starts_with('#'));
    let heading = lines.next().unwrap_or_default();
    assert!(
        heading.starts_with("Key\tType\tSinceVersion\t") && heading.split('\t').count() == 12,
        "the tables have no such columns: {heading}"
    );
    for line in lines {
        if let Some(name) = line.strip_prefix('[') {
            let name = name.strip_suffix(']').expect("a heading ends");
            let is_next = types.last().is_none_or(|last| last.name < name);
            assert!(is_next, "{name} comes after what it stands before");
            types.push(Type {
                name,
                without_keys: 0,
                lines: Vec::new(),
            });
            continue;
        }
        let of = types.last_mut().expect("a line stands under a type");
        let Some((number, cells)) = line.split_once('\t') else {
            of.without_keys = versions(line);
            continue;
        };
        let cells: Vec<&str> = cells.split('\t').collect();
        assert_eq!(cells.len(), 12, "{}: {line}", of.name);
        of.lines.push((versions(number), cells));
    }
    types
}

/// Holds the types and the lines of each version to the numbers of them that `text` states.
fn counted(text: &str, types: &[Type<'_>]) {
    let stated = text.lines().take_while(|line| line.starts_with('#'));
    let stated: Vec<Vec<&str>> = stated
        .map(|line| line.trim_start_matches("# ").split('\t').collect())
        .filter(|cells: &Vec<&str>| cells.len() == 4)
        .collect();
    assert_eq!(stated.len(), VERSIONS, "a count for each version");
    for (bit, stated) in stated.iter().enumerate() {
        let is_in = |bits: u16| bits >> bit & 1 == 1;
        let lines = |of: &Type<'_>| of.lines.iter().filter(|(bits, _)| is_in(*bits)).count();
        let has = |of: &&Type<'_>| is_in(of.without_keys) || lines(of) > 0;
        let counted = [
            types.iter().filter(has).count(),
            types.iter().map(lines).sum(),
        ];
        let numbers = [stated[1], stated[2]].map(|number| number.parse().expect("a number"));
        assert_eq!(counted, numbers, "PDF {}", stated[0]);
    }
}

/// Writes the tables: each text once, the lines as numbers of texts, and each type with where
/// its lines are.
fn write(path: &Path, types: &[Type<'_>]) {
    let mut texts: BTreeMap<&str, usize> = BTreeMap::new();
    for (_, cells) in types.iter().flat_map(|of| &of.lines) {
        for cell in cells {
            texts.insert(cell, 0);
        }
    }
    for (number, place) in texts.values_mut().enumerate() {
        *place = number;
    }
    assert!(
        texts.len() <= usize::from(u16::MAX),
        "more texts than there are numbers for"
    );

    let mut out = String::from("static TEXTS: &[&str] = &[\n");
    for text in texts.keys() {
        writeln!(out, "    {text:?},").expect("a string takes it");
    }
    out.push_str("];\n\nstatic LINES: &[(u16, [u16; 12])] = &[\n");
    let mut places = Vec::new();
    let mut count = 0;
    for of in types {
        let begins = count;
        for (bits, cells) in &of.lines {
            let cells: Vec<String> = cells.iter().map(|cell| texts[cell].to_string()).collect();
            writeln!(out, "    ({bits}, [{}]),", cells.join(", ")).expect("it does");
            count += 1;
        }
        places.push((begins, count));
    }
    out.push_str("];\n\nstatic TYPES: &[(&str, u16, std::ops::Range<usize>)] = &[\n");
    for (of, (begins, ends)) in types.iter().zip(places) {
        writeln!(
            out,
            "    ({:?}, {}, {begins}..{ends}),",
            of.name, of.without_keys
        )
        .expect("it does");
    }
    out.push_str("];\n");
    std::fs::write(path, out)
        .unwrap_or_else(|error| panic!("{} could not be written: {error}", path.display()));
}
