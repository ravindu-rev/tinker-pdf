//! `tpdf compare`: what differs between two files, or between a revision of a
//! file and the file as it is.
//!
//! `--text` compares their words (`docs/features/content-and-text.md`,
//! "Comparing two documents"), each part a call of the facade's (ruling 11):
//! [`Document::compare_text`], with [`Document::at_revision`] for
//! `--revision`; [`Comparison::serialize`] for the report; and
//! [`Comparison::annotate`] for `--mark`, whose file is an update of the one it
//! marks and not a rewrite of it, so a signature over it covers what it
//! covered, an encrypted file stays as encrypted as it was, and neither the
//! font nor the image policy has a say.
//!
//! The status tells the outcomes apart: 0 when nothing differs, 1 when
//! something does, and 2 when the two were not compared, or a file that was
//! asked for was not written.

use std::collections::BTreeSet;
use std::io::Write;

use tinker_pdf::{
    CompareError, ComparedDocument, Comparison, ComparisonFormat, Document, TextFormat, WriteMode,
    WriteOptions,
};

use crate::revisions::refused;
use crate::writing::{needs_out, open_input, pages, plural, takes_only};
use crate::{open, Options, Reads};

/// The status of two documents that do not differ.
pub(crate) const SAME: u8 = 0;
/// The status of two that do.
pub(crate) const DIFFERENT: u8 = 1;
/// The status of a comparison that was not made, or not written.
pub(crate) const NOT_COMPARED: u8 = 2;

/// The verb: what differs written to `out`, or to `err` why the two were not
/// compared; the exit status.
pub(crate) fn run(options: &Options, out: &mut impl Write, err: &mut impl Write) -> u8 {
    match compare(options) {
        Ok((comparison, report)) => {
            if !options.quiet {
                let _ = out.write_all(report.as_bytes());
            }
            match comparison.changes.is_empty() {
                true => SAME,
                false => DIFFERENT,
            }
        }
        Err(message) => {
            let _ = writeln!(err, "tpdf: {message}");
            NOT_COMPARED
        }
    }
}

/// One of the two documents, with what a line calls it.
struct Side {
    name: String,
    document: Document,
}

/// The comparison asked for, and what is printed of it: its report, or with
/// `--mark` what was written.
fn compare(options: &Options) -> Result<(Comparison, String), String> {
    takes_only(
        options,
        "compare",
        &[
            "--text",
            "--revision",
            "--json",
            "--mark",
            "--out",
            "--password",
            "--quiet",
        ],
    )?;
    if !options.words {
        return Err("compare needs what to compare: --text, the words of the two".to_string());
    }
    let json = options.format == Some(TextFormat::Json);
    if options.mark.is_none() && options.out.is_some() {
        return Err("--out is where --mark writes its file".to_string());
    }
    let out = match options.mark {
        Some(_) if json => {
            return Err("--json is a form of the report, and --mark prints none".to_string())
        }
        Some(which) => Some((which, needs_out(options, "compare --mark", "FILE")?)),
        None => None,
    };

    let [old, new] = sides(options)?;
    let compared = old.document.compare_text(&new.document);
    let comparison = compared.map_err(|error| match error {
        CompareError::Unreadable { document, error } => {
            let side = match document {
                ComparedDocument::Old => &old,
                ComparedDocument::New => &new,
            };
            format!("{}: {error}", side.name)
        }
        error => error.to_string(),
    })?;
    let report = match out {
        Some((which, path)) => marked(&comparison, which, [&old, &new], path)?,
        None => comparison.serialize(match json {
            true => ComparisonFormat::Json,
            false => ComparisonFormat::Text,
        }),
    };
    Ok((comparison, report))
}

/// The old document and the new one: the two files in the order given, or with
/// `--revision` the one file's revision and the file.
fn sides(options: &Options) -> Result<[Side; 2], String> {
    let count = options.files.len();
    if let Some(number) = options.revision {
        let [path] = options.files.as_slice() else {
            return Err(format!(
                "compare --revision compares one file with itself and was given {count}"
            ));
        };
        let document = open_input(path, options)?;
        let old = document
            .at_revision(number)
            .map_err(|error| refused(&error, path, number, &document))?;
        return Ok([
            Side {
                name: format!("{path}, revision {number}"),
                document: old,
            },
            Side {
                name: path.clone(),
                document,
            },
        ]);
    }
    let [old, new] = options.files.as_slice() else {
        return Err(format!(
            "compare compares two files and was given {count}; one alone is compared with \
             a revision of it, --revision N"
        ));
    };
    let side = |path: &String| {
        let password = options.password.as_deref();
        let (document, _) = open(path, Reads::Whole, password, None, options.metric_matching)?;
        Ok::<_, String>(Side {
            name: path.clone(),
            document,
        })
    };
    let sides = [side(old)?, side(new)?];
    // The password is for whichever of the two is encrypted.
    if options.password.is_some() && !sides.iter().any(|side| side.document.is_encrypted()) {
        return Err(format!(
            "neither {old} nor {new} is encrypted, so --password opens nothing"
        ));
    }
    Ok(sides)
}

/// `--mark old|new --out FILE`: that one of the two with the changes marked on
/// its pages, appended to it. The report is not printed, so what could not be
/// marked and what the comparison warns of is said here.
fn marked(
    comparison: &Comparison,
    which: ComparedDocument,
    [old, new]: [&Side; 2],
    out: &str,
) -> Result<String, String> {
    let side = match which {
        ComparedDocument::Old => old,
        ComparedDocument::New => new,
    };
    let mut editor = side.document.editor();
    let marks = comparison.annotate(&mut editor, which);
    let bytes = editor.save(&WriteOptions {
        mode: WriteMode::Incremental,
        ..WriteOptions::default()
    });
    std::fs::write(out, &bytes).map_err(|e| format!("writing {out}: {e}"))?;

    let changes = comparison.changes.len();
    let mut said = format!(
        "  {} to {}: {}\n",
        old.name,
        new.name,
        plural(changes, "change", "changes")
    );
    let on: BTreeSet<usize> = marks.iter().map(|mark| mark.change).collect();
    if on.len() < changes {
        said += &format!(
            "  {} with no place in {} to mark\n",
            plural(changes - on.len(), "change", "changes"),
            side.name
        );
    }
    for warning in &comparison.warnings {
        said += &format!("  warning: {warning}\n");
    }
    said += &format!(
        "wrote {out} ({}, {}, {} bytes)\n",
        pages(editor.page_count()),
        plural(marks.len(), "mark", "marks"),
        bytes.len()
    );
    Ok(said)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::written_support::{rewritten, Key, Locked};
    use tinker_pdf::{AnnotationKind, CompareWarning};

    fn fixture(name: &str) -> String {
        format!("{}/../../testdata/{name}", env!("CARGO_MANIFEST_DIR"))
    }

    /// `name` in a directory of `test`'s own, with no file there yet.
    fn scratch(test: &str, name: &str) -> String {
        let dir = std::env::temp_dir().join(format!("tpdf-compare-{test}"));
        std::fs::create_dir_all(&dir).expect("a scratch directory");
        let path = dir.join(name).to_string_lossy().replace('\\', "/");
        let _ = std::fs::remove_file(&path);
        path
    }

    /// A run of the verb over `args`: its standard output, its standard error
    /// and its status.
    fn asked(args: &[&str]) -> (String, String, u8) {
        let args: Vec<String> = args.iter().map(|arg| (*arg).to_string()).collect();
        let options = Options::of("compare", &args).expect("the arguments parse");
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let status = run(&options, &mut out, &mut err);
        let text = |bytes| String::from_utf8(bytes).expect("text");
        (text(out), text(err), status)
    }

    fn opened(path: &str, password: Option<&str>) -> Document {
        let document = Document::open(std::fs::read(path).expect("the file")).expect("it opens");
        if let Some(password) = password {
            document.authenticate(password).expect("its password");
        }
        document
    }

    /// The two versions of one lease.
    fn leases() -> [String; 2] {
        ["versions/lease-1.pdf", "versions/lease-2.pdf"].map(fixture)
    }

    /// What was done to the first of them to make the second, as
    /// `testdata/versions.py` lists it, in the order of the second.
    const LEASE: &str = concat!(
        "page 1: replaced\n",
        "- one year\n",
        "+ two years\n",
        "page 1: replaced\n",
        "- 1,150\n",
        "+ 1,200\n",
        "page 1: inserted\n",
        "+ in advance,\n",
        "page 1: deleted\n",
        "- The telephone is in the tenant's name.\n",
        "page 2, now page 1: set another way\n",
        "  Either of them may end this lease by three months' notice in writing.\n",
        "- in Helvetica 11 #000000\n",
        "+ in Helvetica-Bold 11 #000000\n",
        "page 1, now page 2: moved\n",
        "- The landlord keeps the roof, the gutters and the outer walls in good repair.\n",
        "+ The landlord keeps the roof, the gutters and all walls in good repair.\n",
        "page 1, now page 2: replaced\n",
        "- the outer\n",
        "+ all\n",
        "page 2: inserted\n",
        "+ The garden is for both houses, and each of them cuts half of the grass.\n",
    );

    /// **The report is the facade's, whichever two files are compared**: over
    /// pairs of the committed fixtures, one with itself, one with an encrypted
    /// one and the two versions of one text, in either order and either format.
    #[test]
    fn the_report_is_the_facades_over_the_fixtures() {
        let [one, two] = leases();
        let [text, outline, form, locked] = [
            "simple-text.pdf",
            "outline-3level.pdf",
            "form-fields.pdf",
            "encrypted-aes256.pdf",
        ]
        .map(fixture);
        let key = Some("open-sesame");
        for (old, new, password) in [
            (&one, &two, None),
            (&two, &one, None),
            (&text, &outline, None),
            (&outline, &text, None),
            (&form, &one, None),
            (&text, &text, None),
            (&locked, &text, key),
            (&text, &locked, key),
            (&locked, &locked, key),
        ] {
            let encrypted = |path: &String| password.filter(|_| *path == locked);
            let (before, after) = (opened(old, encrypted(old)), opened(new, encrypted(new)));
            let comparison = before.compare_text(&after).expect("compared");
            let status = u8::from(!comparison.changes.is_empty());
            assert_eq!(status, u8::from(old != new), "{old} and {new}");
            for (flag, format) in [
                (None, ComparisonFormat::Text),
                (Some("--json"), ComparisonFormat::Json),
            ] {
                let mut args = vec!["--text", old, new];
                args.extend(password.into_iter().flat_map(|key| ["--password", key]));
                args.extend(flag);
                let report = comparison.serialize(format);
                assert_eq!(asked(&args), (report, String::new(), status), "{args:?}");
                args.push("--quiet");
                let silent = (String::new(), String::new(), status);
                assert_eq!(asked(&args), silent, "{args:?}");
            }
        }
    }

    /// **What was done to the lease is what is printed**: each edit, on the
    /// pages it is on, and nothing of the lines and the page that only broke
    /// elsewhere.
    #[test]
    fn two_versions_of_a_lease_are_compared() {
        let [one, two] = leases();
        let (report, _, status) = asked(&["--text", &one, &two]);
        assert_eq!(status, DIFFERENT);
        assert_eq!(report, LEASE);
        let (report, _, status) = asked(&["--text", &one, &one]);
        assert_eq!((report.as_str(), status), ("nothing changed\n", SAME));
    }

    /// `--revision` compares that revision of a file with the file: the same
    /// changes that the two have as files of their own.
    #[test]
    fn a_file_is_compared_with_a_revision_of_it() {
        let [one, two] = leases();
        let first = std::fs::read(&one).expect("the fixture");
        let new = opened(&two, None);
        let mut editor = opened(&one, None).editor();
        let count = editor.page_count();
        for page in 0..new.page_count() {
            let put = editor.import_page(new.cos(), page, count + page);
            assert!(put.is_some());
        }
        for _ in 0..count {
            assert!(editor.delete_page(0));
        }
        let second = editor.save(&WriteOptions {
            mode: WriteMode::Incremental,
            ..WriteOptions::default()
        });
        rewritten("a lease updated in its file", &first, &second);
        let path = scratch("revision", "lease.pdf");
        std::fs::write(&path, &second).expect("a scratch file");

        for flag in [None, Some("--json")] {
            let run = |args: &[&str]| asked(&[args, flag.as_slice()].concat());
            let expected = run(&["--text", &one, &two]);
            assert_eq!(run(&["--text", &path, "--revision", "1"]), expected);
        }
        let same = ("nothing changed\n".to_string(), String::new(), SAME);
        assert_eq!(asked(&["--text", &path, "--revision", "2"]), same);
        let refusal = format!("tpdf: {path} has 2 revisions, so there is no revision 3\n");
        let refused = (String::new(), refusal, NOT_COMPARED);
        assert_eq!(asked(&["--text", &path, "--revision", "3"]), refused);
    }

    /// `--mark` writes either of the two with the facade's marks on it: the
    /// file as it was and an update after it, which is as valid, says the same
    /// words and stays as encrypted.
    #[test]
    fn either_file_is_written_with_the_changes_marked() {
        let [one, two] = leases();
        let locked = fixture("encrypted-aes256.pdf");
        let key = "open-sesame";
        for (old, new, which, password) in [
            (&one, &two, "old", None),
            (&one, &two, "new", None),
            (&locked, &two, "old", Some(key)),
            (&two, &locked, "new", Some(key)),
            (&two, &two, "new", None),
        ] {
            let out = scratch("mark", "marked.pdf");
            let mut args = vec!["--text", old, new, "--mark", which, "--out", &out];
            args.extend(password.into_iter().flat_map(|key| ["--password", key]));
            let (said, wrong, status) = asked(&args);
            assert_eq!((wrong.as_str(), status), ("", u8::from(old != new)));

            let path = if which == "old" { old } else { new };
            let opens = |of: &String| password.filter(|_| *of == locked);
            let comparison = opened(old, opens(old))
                .compare_text(&opened(new, opens(new)))
                .expect("compared");
            let count = comparison.changes.len();
            let before = std::fs::read(path).expect("the file");
            let after = std::fs::read(&out).expect("the marked file");
            assert!(after.starts_with(&before), "an update: {args:?}");
            let marked = match password {
                None => rewritten("a lease marked", &before, &after),
                Some(key) => {
                    let [before, after] = [&before, &after].map(|bytes| Locked {
                        bytes: bytes.clone(),
                        key: Key::Password(key),
                    });
                    rewritten("an encrypted file marked", before, after)
                }
            };
            assert_eq!(marked.is_encrypted(), password.is_some());
            let marks: Vec<_> = (0..marked.page_count())
                .flat_map(|page| marked.page(page).expect("a page").annotations())
                .collect();
            assert_eq!(marks.len(), count, "each change on one page here");
            assert!(marks.iter().all(|mark| matches!(
                mark.kind,
                AnnotationKind::Highlight | AnnotationKind::Caret
            )));
            let same = opened(path, opens(path)).compare_text(&marked);
            assert_eq!(same, Ok(Comparison::default()));
            assert_eq!(
                said,
                format!(
                    "  {old} to {new}: {}\nwrote {out} ({}, {}, {} bytes)\n",
                    plural(count, "change", "changes"),
                    pages(marked.page_count()),
                    plural(count, "mark", "marks"),
                    after.len()
                )
            );
        }
    }

    /// The report is not printed with `--mark`, so a change that has no place
    /// in the file to be marked at and a warning of the comparison are said
    /// beside what was written.
    #[test]
    fn what_is_not_marked_is_said() {
        let [one, _] = leases();
        let picture = fixture("formats/picture.png");
        let out = scratch("unmarked", "marked.pdf");
        let (said, _, _) = asked(&["--text", &picture, &one, "--mark", "old", "--out", &out]);
        let lines: Vec<&str> = said.lines().collect();
        assert_eq!(
            lines[..2],
            [
                format!("  {picture} to {one}: 2 changes"),
                format!("  1 change with no place in {picture} to mark"),
            ]
        );
        assert!(lines[2].starts_with(&format!("wrote {out} (1 page, 1 mark, ")));
        assert_eq!(lines.len(), 3);
        let page = opened(&out, None).page(0).expect("a page");
        assert_eq!(page.annotations().len(), 1, "where a running head would be");

        let side = |name: &str| Side {
            name: name.to_string(),
            document: opened(&one, None),
        };
        let comparison = Comparison {
            changes: Vec::new(),
            warnings: vec![CompareWarning::NotTheFewest { cuts: 2 }],
        };
        let sides = [&side("a"), &side("b")];
        let said = marked(&comparison, ComparedDocument::Old, sides, &out).expect("written");
        let warned = format!("  warning: {}\n", comparison.warnings[0]);
        assert!(said.starts_with(&("  a to b: 0 changes\n".to_string() + &warned)));
    }

    /// What it cannot compare, or would do something else for, is refused by
    /// name, and nothing is written.
    #[test]
    fn what_compare_does_not_take_is_refused() {
        let [one, two] = leases();
        let locked = fixture("encrypted-aes256.pdf");
        let out = scratch("refused", "out.pdf");
        let given = |count: u32| {
            format!(
                "compare compares two files and was given {count}; one alone is compared with \
                 a revision of it, --revision N"
            )
        };
        for (args, refusal) in [
            (
                vec![&one[..], &two],
                "compare needs what to compare: --text, the words of the two".to_string(),
            ),
            (vec!["--text", &one], given(1)),
            (vec!["--text", &one, &two, &one], given(3)),
            (
                vec!["--text", &one, &two, "--revision", "1"],
                "compare --revision compares one file with itself and was given 2".to_string(),
            ),
            (
                vec!["--text", &one, &two, "--out", &out],
                "--out is where --mark writes its file".to_string(),
            ),
            (
                vec!["--text", &one, &two, "--mark", "new"],
                "compare --mark needs --out FILE".to_string(),
            ),
            (
                vec![
                    "--text", &one, &two, "--mark", "new", "--out", &out, "--json",
                ],
                "--json is a form of the report, and --mark prints none".to_string(),
            ),
            (
                vec!["--text", &one, &two, "--password", "one"],
                format!("neither {one} nor {two} is encrypted, so --password opens nothing"),
            ),
            (
                vec!["--text", &one, &locked],
                format!("{locked}: the password was not accepted"),
            ),
            (
                vec!["--text", &one, &two, "--xml"],
                "compare takes no --xml".to_string(),
            ),
            (
                vec!["--text", &one, &two, "--font-policy", "keep"],
                "compare takes no --font-policy".to_string(),
            ),
        ] {
            let refused = (String::new(), format!("tpdf: {refusal}\n"), NOT_COMPARED);
            assert_eq!(asked(&args), refused, "{args:?}");
        }
        let none = scratch("refused", "none.pdf");
        let (said, wrong, status) = asked(&["--text", &one, &none]);
        assert_eq!((said.as_str(), status), ("", NOT_COMPARED));
        assert!(wrong.contains(&none), "{wrong}");
        let parse = |args: &[&str]| {
            let args: Vec<String> = args.iter().map(|arg| (*arg).to_string()).collect();
            Options::of("compare", &args).map(|_| ())
        };
        assert_eq!(
            parse(&["--text", &one, &two, "--mark", "both"]),
            Err("`--mark both`: the two are `old` and `new`".to_string())
        );
        assert_eq!(
            parse(&["--text", &one, "--revision", "0"]),
            Err("revisions are numbered from 1".to_string())
        );
        assert!(!std::path::Path::new(&out).exists(), "nothing is written");
        assert!(crate::USAGE.contains("tpdf compare"));
    }
}
