//! What `tpdf check` exits with, which is a contract: nothing where nothing was found, and with
//! `--strict` the status of the first part of a file that has a defect. Each part is damaged in a
//! file that this engine wrote, by as many bytes as there were, so that nothing else of it is.

use std::path::PathBuf;
use std::process::{Command, Output};

use tinker_pdf::{
    ArchivalLevel, ArchivalPart, ArchivalProfile, DefectCategory, DestKind, DeviceSpace,
    DocumentBuilder, Encryption, Target, WriteOptions, SRGB_PROFILE,
};

#[path = "../../../crates/tinker-pdf/tests/written_support/mod.rs"]
mod written_support;
use written_support::authored;

/// `tpdf check` with `args`.
fn check(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_tpdf"))
        .arg("check")
        .args(args)
        .output()
        .expect("tpdf runs")
}

/// The file `name` in a directory of `test`'s own, of `bytes`.
fn file(test: &str, name: &str, bytes: &[u8]) -> String {
    let directory: PathBuf = [env!("CARGO_TARGET_TMPDIR"), "check", test]
        .iter()
        .collect();
    std::fs::create_dir_all(&directory).expect("a directory");
    let path = directory.join(format!("{name}.pdf"));
    std::fs::write(&path, bytes).expect("a file");
    path.to_string_lossy().into_owned()
}

/// A document of two pages with a link from the first to the second, as a save by `options`
/// writes it.
fn document(options: &WriteOptions) -> Vec<u8> {
    let mut builder = DocumentBuilder::new();
    builder.add_page(200.0, 100.0, |page| {
        page.fill_rect(10.0, 10.0, 50.0, 50.0, 0.5);
        let second = Target::Page {
            index: 1,
            view: DestKind::Fit,
        };
        assert!(page.link(10.0, 10.0, 60.0, 60.0, &second));
    });
    builder.add_page(200.0, 100.0, |page| {
        // Enough of it to be worth compressing.
        for at in 0..40 {
            page.fill_rect(10.0 + 2.0 * f64::from(at), 10.0, 1.0, 50.0, 0.25);
        }
    });
    let built = authored("a document of two pages", builder.finish());
    let bytes = built.editor().save(options);
    authored("the document as it is saved", &bytes[..]);
    bytes
}

/// Where `needle` first stands in `bytes` past `from`.
fn past(bytes: &[u8], from: usize, needle: &[u8]) -> usize {
    let at = bytes[from..]
        .windows(needle.len())
        .position(|within| within == needle);
    let at = at.unwrap_or_else(|| panic!("no {}", String::from_utf8_lossy(needle)));
    from + at + needle.len()
}

/// `bytes` with the digit behind `needle`, itself behind `anchor`, one more, or a zero for a
/// nine.
fn one_more(bytes: Vec<u8>, anchor: &[u8], needle: &[u8]) -> Vec<u8> {
    another_digit(bytes, anchor, needle, |digit| (digit + 1) % 10)
}

/// `bytes` with the digit behind `needle`, itself behind `anchor`, what `other` makes of it.
fn another_digit(mut bytes: Vec<u8>, anchor: &[u8], needle: &[u8], other: fn(u8) -> u8) -> Vec<u8> {
    let at = past(&bytes, past(&bytes, 0, anchor), needle);
    assert!(bytes[at].is_ascii_digit());
    bytes[at] = b'0' + other(bytes[at] - b'0');
    bytes
}

/// `bytes` with the last letter of the first `name` behind `anchor` another one.
fn another_name(mut bytes: Vec<u8>, anchor: &[u8], name: &[u8]) -> Vec<u8> {
    let at = past(&bytes, past(&bytes, 0, anchor), name) - 1;
    bytes[at] = b'x';
    bytes
}

/// For each category a file that has a defect of it and of no other.
fn damaged() -> Vec<(DefectCategory, Vec<u8>)> {
    let usual = WriteOptions::default;
    let plain = || document(&usual());
    let of = |options: WriteOptions| document(&options);
    // The first entry of the table that is not the head of the free list.
    let mut misled = plain();
    let entries = past(&misled, 0, b"\nxref\n");
    let entries = past(&misled, entries, b"\n") + 20;
    let last = entries + 9;
    misled[last] = b'0' + (misled[last] - b'0' + 1) % 10;
    let mut appended = plain();
    appended.extend(b"and more\n");
    let mut torn = of(WriteOptions {
        compress: true,
        ..usual()
    });
    let data = past(&torn, past(&torn, 0, b"/FlateDecode"), b"stream\n");
    torn[data + 4] ^= 0xFF;
    vec![
        (DefectCategory::CrossReference, misled),
        (
            DefectCategory::StreamLengths,
            one_more(plain(), b"obj", b"/Length "),
        ),
        (
            DefectCategory::Encryption,
            another_name(
                of(WriteOptions {
                    encryption: Some(Encryption {
                        user_password: String::new(),
                        owner_password: "owner".to_string(),
                        permissions: -4,
                        entropy: [7; 48],
                    }),
                    ..usual()
                }),
                b"trailer",
                b"/ID",
            ),
        ),
        (
            DefectCategory::Linearization,
            one_more(
                of(WriteOptions {
                    linearize: true,
                    ..usual()
                }),
                b"/Linearized",
                b"/N ",
            ),
        ),
        (
            DefectCategory::ObjectStreams,
            // One object fewer than it has.
            another_digit(
                of(WriteOptions {
                    object_streams: true,
                    compress: false,
                    ..usual()
                }),
                b"/ObjStm",
                b"/N ",
                |digit| digit - 1,
            ),
        ),
        (
            DefectCategory::PageTree,
            one_more(plain(), b"/Pages", b"/Count "),
        ),
        (DefectCategory::FileFrame, appended),
        (
            DefectCategory::Objects,
            one_more(plain(), b"/Contents ", b" "),
        ),
        (DefectCategory::StreamData, torn),
        (
            DefectCategory::Document,
            another_name(plain(), b"/Annot", b"/Dest"),
        ),
    ]
}

/// The status of each category, as `tpdf help check` and the feature doc have it.
const STATUSES: [(DefectCategory, i32); 10] = [
    (DefectCategory::CrossReference, 3),
    (DefectCategory::StreamLengths, 4),
    (DefectCategory::Encryption, 5),
    (DefectCategory::Linearization, 6),
    (DefectCategory::ObjectStreams, 7),
    (DefectCategory::PageTree, 8),
    (DefectCategory::FileFrame, 9),
    (DefectCategory::Objects, 10),
    (DefectCategory::StreamData, 11),
    (DefectCategory::Document, 12),
];

fn status_of(category: DefectCategory) -> i32 {
    let found = STATUSES.iter().find(|(of, _)| *of == category);
    found.expect("every category has one").1
}

/// The categories that the command says a file has defects in, by the line under the file.
fn named(said: &str) -> Vec<String> {
    let line = said
        .lines()
        .find_map(|line| line.trim().strip_prefix("defects in "));
    let line = line.unwrap_or_else(|| panic!("no defects in:\n{said}"));
    let name = |part: &str| part.split(' ').next().unwrap_or_default().to_string();
    line.split(", ").map(name).collect()
}

/// **A file with nothing wrong exits with zero**, however it is laid out, and one with a defect
/// with the status of the part it is in. Without `--strict` the file opens, and that is all it
/// is asked.
#[test]
fn each_category_exits_with_its_status() {
    const TEST: &str = "each_category";
    let clean = file(TEST, "clean", &document(&WriteOptions::default()));
    for args in [&[clean.as_str()][..], &["--strict", &clean]] {
        let out = check(args);
        assert_eq!(out.status.code(), Some(0), "{args:?}: {out:?}");
        assert_eq!(out.stderr, b"", "{args:?}");
    }
    let mut met = Vec::new();
    for (category, bytes) in damaged() {
        let name = category.as_str();
        let path = file(TEST, name, &bytes);
        let out = check(&["--strict", &path]);
        let said = String::from_utf8_lossy(&out.stdout);
        assert_eq!(named(&said), [name], "{name}:\n{said}");
        assert_eq!(
            out.status.code(),
            Some(status_of(category)),
            "{name}:\n{said}"
        );
        let why = format!("tpdf: 1 files did not validate: {name}\n");
        assert_eq!(String::from_utf8_lossy(&out.stderr), why);
        assert_eq!(check(&[&path]).status.code(), Some(0), "{name}: it opens");
        met.push(category);
    }
    assert_eq!(met, DefectCategory::ALL, "each has a file");
}

/// **Of several parts that have a defect the first is what it exits with**, whichever file it is
/// in and in whatever order they are given, and every one of them is named. A file that does not
/// open is a failure of another kind, and goes before them.
#[test]
fn of_several_the_first_is_what_it_exits_with() {
    const TEST: &str = "of_several";
    let files: Vec<String> = damaged()
        .iter()
        .map(|(category, bytes)| file(TEST, category.as_str(), bytes))
        .collect();
    let (tree, data) = (files[5].as_str(), files[8].as_str());
    for args in [["--strict", tree, data], ["--strict", data, tree]] {
        let out = check(&args);
        assert_eq!(out.status.code(), Some(8), "{args:?}: {out:?}");
        let why = "tpdf: 2 files did not validate: page-tree, stream-data\n";
        assert_eq!(String::from_utf8_lossy(&out.stderr), why, "{args:?}");
    }
    // Two in one file.
    let both = one_more(document(&WriteOptions::default()), b"/Pages", b"/Count ");
    let both = one_more(both, b"obj", b"/Length ");
    let both = file(TEST, "both", &both);
    let out = check(&["--strict", &both]);
    let said = String::from_utf8_lossy(&out.stdout);
    assert_eq!(named(&said), ["stream-lengths", "page-tree"], "{said}");
    assert_eq!(out.status.code(), Some(4), "{said}");

    let none = file(TEST, "none", b"no document");
    let out = check(&["--strict", &both, &none]);
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert_eq!(check(&["--no-such-flag"]).status.code(), Some(2));
}

/// The help states the contract: the status of each category, beside its name.
/// **A file that its standard's rules were not held to the end of has not passed**, though they
/// find nothing in what they read: the content of its page is torn where it is compressed, which
/// is said, and the status is that of a file that failed.
#[test]
fn a_file_that_was_not_judged_to_its_end_has_not_passed() {
    let mut builder = DocumentBuilder::archival(ArchivalProfile {
        part: ArchivalPart::Two,
        level: Some(ArchivalLevel::B),
        destination_profile: SRGB_PROFILE.to_vec(),
        destination_space: DeviceSpace::Rgb,
        output_condition: "sRGB IEC 61966-2-1".to_string(),
        language: None,
    });
    builder.add_page(200.0, 100.0, |page| {
        for at in 0..40 {
            page.fill_rect(10.0 + 2.0 * f64::from(at), 10.0, 1.0, 50.0, 0.25);
        }
    });
    let bytes = builder.finish_archival().expect("nothing is refused");
    let bytes = authored("an archived page", bytes);
    let bytes = bytes.editor().save(&WriteOptions {
        compress: true,
        ..WriteOptions::default()
    });
    authored("an archived page, compressed", &bytes[..]);
    let whole = file("judged", "whole", &bytes);
    let passed = check(&["--pdfa", &whole]);
    let said = String::from_utf8_lossy(&passed.stdout).into_owned();
    assert_eq!(passed.status.code(), Some(0), "{said}");
    assert!(!said.contains("did not get to"), "{said}");
    assert!(!said.contains("not judged"), "{said}");

    // The page's content is the stream that is no metadata and no profile.
    let page = past(&bytes, 0, b"/Contents ");
    let digits = bytes[page..]
        .iter()
        .take_while(|byte| byte.is_ascii_digit());
    let object = String::from_utf8_lossy(&bytes[page..page + digits.count()]).into_owned();
    let mut torn = bytes.clone();
    let at = past(&torn, 0, format!("\n{object} 0 obj").as_bytes());
    let data = past(&torn, past(&torn, at, b"/FlateDecode"), b"stream\n");
    // Its first block says that it is of the kind that there is none of (RFC 1951, 3.2.3).
    torn[data + 2] |= 0b110;
    let torn = file("judged", "torn", &torn);
    let failed = check(&["--pdfa", &whole, &torn]);
    let said = String::from_utf8_lossy(&failed.stdout).into_owned();
    assert_eq!(failed.status.code(), Some(1), "{said}");
    let unread =
        format!("pdfa did not get to all the data of object {object} 0, which page 1 draws");
    assert_eq!(said.matches("did not get to").count(), 1, "{said}");
    assert!(said.contains(&unread), "{said}");
    assert!(said.contains("0 with conformance findings"), "{said}");
    assert!(said.contains("1 not judged to their end"), "{said}");
    let why = String::from_utf8_lossy(&failed.stderr).into_owned();
    assert!(
        why.contains("1 files were not judged to their end"),
        "{why}"
    );
}

#[test]
fn the_help_states_each_status() {
    let help = Command::new(env!("CARGO_BIN_EXE_tpdf"))
        .args(["help", "check"])
        .output()
        .expect("tpdf runs");
    let help = String::from_utf8(help.stdout).expect("UTF-8");
    let stated: Vec<(String, i32)> = help
        .lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            let status = words.next()?.parse().ok()?;
            Some((words.next()?.to_string(), status))
        })
        .collect();
    let is: Vec<(String, i32)> = DefectCategory::ALL
        .iter()
        .map(|category| (category.as_str().to_string(), status_of(*category)))
        .collect();
    assert_eq!(stated, is, "{help}");
}
